use crate::calculatorfinance_lib::trade_type;
use crate::data::{NewTrade, Store, Trade};
use crate::check_date;
use libcalculatorfinance::{calculate_risk_initial, calculate_risk_percentage_initial, calculate_stoploss_initial};
use std::path::{Path,PathBuf};
use crate::data::database_path_from;

#[test]
fn upgrades_existing_database_to_premarket_schema()
{
    let path = std::env::temp_dir().join(format!(
        "capitalcommander-review-migration-{}-{}.sqlite3",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
    ));
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../migrations/0001_initial.sql")).unwrap();
    connection.execute_batch(
        "INSERT INTO t_trade_cost(commission_buy, tax_buy) VALUES (0, 0);
         INSERT INTO t_trade_calculated DEFAULT VALUES;
         INSERT INTO t_trade_review DEFAULT VALUES;
         INSERT INTO t_trade(trade_calculated_id, product_id, trade_cost_id, trade_review_id, pool_id,
                             date_buy, is_long, shares_buy, price_buy)
         VALUES (1, 1, 1, 1, 1, '2026-01-01', 1, 1, 1);"
    ).unwrap();
    connection.pragma_update(None, "user_version", 1).unwrap();
    drop(connection);

    let store = Store::open(&path).unwrap();
    let version: i64 = store.connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(version, 3);
    let columns: Vec<String> = store.connection.prepare("PRAGMA table_info(t_trade_review)").unwrap()
        .query_map([], |row| row.get(1)).unwrap().map(Result::unwrap).collect();
    assert!(columns.contains(&"image".to_string()));
    let premarket_columns: Vec<String> = store.connection.prepare("PRAGMA table_info(t_trade_premarket)").unwrap()
        .query_map([], |row| row.get(1)).unwrap().map(Result::unwrap).collect();
    assert!(premarket_columns.contains(&"analysis".to_string()));
    assert!(premarket_columns.contains(&"image".to_string()));
    assert_eq!(store.load().unwrap().trades[0].premarket, "");
    let linked_trade: i64 = store.connection.query_row(
        "SELECT trade_id FROM t_trade_premarket", [], |row| row.get(0)
    ).unwrap();
    assert_eq!(linked_trade, 1);
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn upgrades_version_two_database_to_premarket_schema()
{
    let path = std::env::temp_dir().join(format!(
        "capitalcommander-premarket-migration-{}-{}.sqlite3",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
    ));
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../migrations/0001_initial.sql")).unwrap();
    connection.execute_batch(include_str!("../migrations/0002_trade_review_image.sql")).unwrap();
    connection.pragma_update(None, "user_version", 2).unwrap();
    drop(connection);

    let store = Store::open(&path).unwrap();
    let version: i64 = store.connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(version, 3);
    store.connection.prepare("SELECT analysis, image FROM t_trade_premarket").unwrap();
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn table_reals_use_two_decimal_places_and_dot_separator()
{
    assert_eq!(crate::format_table_real(12.0), "12.00");
    assert_eq!(crate::format_table_real(12.345), "12.35");
    assert_eq!(crate::format_table_signed_real(-1.5), "-1.50");
    assert_eq!(crate::format_table_signed_real(1.5), "+1.50");
}

#[test]
fn loads_product_tick_and_tick_value()
{
    let store = Store::open(Path::new(":memory:")).unwrap();
    store.connection.execute(
        "UPDATE t_product SET tick = 0.25, tick_value = 12.5 WHERE name = 'FDX'",
        [],
    ).unwrap();
    let journal = store.load().unwrap();
    let product = journal.products.iter().find(|product| product.name == "FDX").unwrap();
    assert_eq!(product.tick, 0.25);
    assert_eq!(product.tick_value, 12.5);
}

#[test]
fn review_preview_truncates_only_after_50_characters()
{
    let review = format!("{}étail", "a".repeat(49));
    assert_eq!(crate::review_preview(&review), format!("{}...", "a".repeat(47)));
    let exactly_50 = format!("{}é", "a".repeat(49));
    assert_eq!(crate::review_preview(&exactly_50), exactly_50);
    assert_eq!(crate::review_preview("Short review"), "Short review");
}

#[test]
fn min_target_uses_entry_side_and_hides_incomplete_input()
{
    let long = crate::min_target(["100", "10", "5", "10"], true, 1.0).unwrap();
    let short = crate::min_target(["100", "10", "5", "10"], false, 1.0).unwrap();
    // Long: entry cost is 1,050 plus two commissions; proceeds retain 95% after tax.
    // Short: entry proceeds are 950 less two commissions; cover costs 105%.
    assert!((long - 1070.0 / 9.5).abs() < 1e-10);
    assert!((short - 930.0 / 10.5).abs() < 1e-10);
    assert_eq!(crate::min_target(["", "10", "5", "10"], true, 1.0), None);
    assert_eq!(crate::min_target(["100", "0", "5", "10"], false, 1.0), None);
}

#[test]
fn target_uses_initial_risk_for_both_trade_sides()
{
    let long = crate::target(["100", "10", "5", "10"], "90", true, 1.0).unwrap();
    let short = crate::target(["100", "10", "5", "10"], "110", false, 1.0).unwrap();
    // The initial risks at stoploss 90 and 110 are 215 and 225 respectively.
    assert!((long - (1070.0 + 215.0) / 9.5).abs() < 1e-10);
    assert!((short - (930.0 - 225.0) / 10.5).abs() < 1e-10);
    assert_eq!(crate::target(["100", "10", "5", "10"], "", true, 1.0), None);
    assert_eq!(crate::target(["100", "10", "5", "10"], "80", false, 1.0), None);
}

#[test]
fn target_uses_risk_even_when_the_implied_long_stoploss_is_negative()
{
    let minimum = crate::min_target(["100", "10", "0", "0"], true, 1.0).unwrap();
    let target = crate::target(["100", "10", "0", "0"], "-7", true, 1.0).unwrap();

    assert_eq!(minimum, 100.0);
    assert_eq!(target, 207.0);
    assert!(target > minimum);
}

#[test]
fn valid_r_multiple_requires_positive_risk()
{
    let mut trade = Trade {
        id: 1,
        is_deleted: false,
        review: String::new(),
        review_image: None,
        premarket: String::new(),
        premarket_image: None,
        product: "A".into(),
        currency: "EUR".into(),
        date_buy: Some("2026-01-01".into()),
        date_sell: Some("2026-01-02".into()),
        is_long: true,
        shares_buy: Some(1),
        shares_sell: Some(1),
        price_buy: 1.0,
        price_sell: 2.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.0),
        tax_buy: Some(0.0),
        commission_sell: Some(0.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 10.0,
        risk_initial_converted: 10.0,
        risk_actual: Some(10.0),
        risk_actual_converted: Some(10.0),
        risk_percent_initial: None,
        risk_percent_actual: None,
        trade_pool: None,
        trade_pool_converted: None,
        stoploss_initial: None,
        stoploss_actual: None,
        target_minimum: 0.0,
        target_preferred: None,
        profit_loss: Some(-5.0),
        profit_loss_converted: Some(-5.0),
        profit_loss_total: None,
        profit_loss_total_converted: None,
    };
    assert_eq!(trade.r_multiple(), Some(-0.5));
    trade.risk_initial = 0.0;
    assert_eq!(trade.r_multiple(), None);
}

#[test]
fn rejects_invalid_calendar_date()
{
    assert!(check_date("2026-02-29", "Date", false).is_err());
    assert!(check_date("2024-02-29", "Date", false).is_ok());
}

#[test]
fn stoploss_follows_risk_input_for_both_trade_sides()
{
    assert_eq!(
        calculate_stoploss_initial(12.0, 2, 0.0, 0.0, 12.0, 2, 0.0, 0.0, 1.0, 400.0, trade_type(true)),
        10.0
    );
    assert_eq!(
        calculate_stoploss_initial(12.0, 2, 0.0, 0.0, 12.0, 2, 0.0, 0.0, 1.0, 400.0, trade_type(false)),
        14.0
    );
}

#[test]
fn open_short_preview_uses_sell_entry_without_buy_details()
{
    let (price_buy, shares_buy, tax_buy, commission_buy, price_sell, shares_sell, tax_sell, commission_sell) =
        crate::initial_trade_inputs(
            ["0", "", "", ""],
            ["188.70", "383", "0", "0"],
            false,
        ).unwrap();
    let stoploss = calculate_stoploss_initial(
        price_buy, shares_buy, tax_buy, commission_buy,
        price_sell, shares_sell, tax_sell, commission_sell,
        1.0, 75000.0, trade_type(false),
    );
    let risk = calculate_risk_initial(
        price_buy, shares_buy, tax_buy, commission_buy,
        price_sell, shares_sell, tax_sell, commission_sell,
        stoploss, trade_type(false),
    );
    assert!((stoploss - (188.70 + 750.0 / 383.0)).abs() < 1e-10);
    assert!((risk - 750.0).abs() < 1e-8);
    assert!(crate::initial_trade_inputs(
        ["0", "", "", ""], ["188.70", "", "0", "0"], false,
    ).is_none());
}

#[test]
fn risk_percent_follows_entered_stoploss_for_both_trade_sides()
{
    assert_eq!(
        calculate_risk_percentage_initial(12.0, 2, 0.0, 0.0, 12.0, 2, 0.0, 0.0, 10.0, 400.0, trade_type(true)),
        1.0
    );
    assert_eq!(
        calculate_risk_percentage_initial(12.0, 2, 0.0, 0.0, 12.0, 2, 0.0, 0.0, 14.0, 400.0, trade_type(false)),
        1.0
    );
}

#[test]
fn saves_entered_stoploss_and_derived_risk()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let stoploss = 11.25;
    let risk_percent = calculate_risk_percentage_initial(
        12.0, 2, 0.0, 1.0, 0.0, 2, 0.0, 1.0, stoploss, 75000.0, trade_type(true),
    );
    store
        .add_trade(NewTrade {
            product: "FDX".into(),
            date_buy: Some("2026-09-28".into()),
            date_sell: None,
            is_long: true,
            shares_buy: Some(2),
            shares_sell: Some(2),
            price_buy: 12.0,
            price_sell: 0.0,
            exchange_rate_buy: 1.0,
            exchange_rate_sell: 1.0,
            commission_buy: Some(1.0),
            tax_buy: Some(0.0),
            commission_sell: Some(1.0),
            tax_sell: Some(0.0),
            cost_other: 0.0,
            risk_initial: 0.0,
            risk_percent_initial: Some(risk_percent),
            risk_percent_actual: None,
            trade_pool: None,
            stoploss_initial: Some(stoploss),
        })
        .unwrap();
    let trade = &store.load().unwrap().trades[0];
    assert_eq!(trade.stoploss_initial, Some(stoploss));
    assert_eq!(trade.risk_initial, 3.5);
    assert_eq!(trade.risk_percent_initial, Some(risk_percent));
    assert_eq!(trade.currency, "EUR");
    assert_eq!(trade.target_minimum, 13.0);
    assert_eq!(trade.target_preferred, Some(14.75));
    let review: (i64, Option<String>) = store.connection.query_row(
        "SELECT t.trade_review_id, r.review FROM t_trade t JOIN t_trade_review r ON r.trade_review_id = t.trade_review_id",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!(review, (1, None));
    store.save_trade_review(trade.id, "Entry followed the plan.\nExit was early.").unwrap();
    assert_eq!(store.load().unwrap().trades[0].review, "Entry followed the plan.\nExit was early.");
    assert!(store.save_trade_review(999, "Unknown trade").is_err());
    let image = vec![42; 2 * 1024 * 1024];
    assert!(store.add_trade_review_image(trade.id, &image).is_ok());
    assert_eq!(store.load().unwrap().trades[0].review_image.as_deref(), Some(image.as_slice()));
    assert!(store.add_trade_review_image(trade.id, &image).is_err());
    assert!(store.add_trade_review_image(999, &image).is_err());
    assert!(store.delete_trade_review_image(trade.id).is_ok());
    assert!(store.load().unwrap().trades[0].review_image.is_none());
    assert!(store.delete_trade_review_image(trade.id).is_err());
    assert!(store.add_trade_review_image(trade.id, &vec![0; 2 * 1024 * 1024 + 1]).is_err());
    store.save_trade_premarket(trade.id, "Wait for the opening range.").unwrap();
    assert_eq!(store.load().unwrap().trades[0].premarket, "Wait for the opening range.");
    assert!(store.save_trade_premarket(999, "Unknown trade").is_err());
    assert!(store.add_trade_premarket_image(trade.id, &image).is_ok());
    assert_eq!(store.load().unwrap().trades[0].premarket_image.as_deref(), Some(image.as_slice()));
    assert!(store.add_trade_premarket_image(trade.id, &image).is_err());
    assert!(store.delete_trade_premarket_image(trade.id).is_ok());
    assert!(store.load().unwrap().trades[0].premarket_image.is_none());
    assert!(store.delete_trade_premarket_image(trade.id).is_err());
    assert!(store.add_trade_premarket_image(trade.id, &vec![0; 2 * 1024 * 1024 + 1]).is_err());
    store.abandon_trade(trade.id).unwrap();
    assert!(store.load().unwrap().trades[0].is_deleted);
    let deleted: i64 = store.connection.query_row(
        "SELECT is_deleted FROM t_trade WHERE trade_id = ?1", [trade.id], |row| row.get(0)
    ).unwrap();
    assert_eq!(deleted, 1);
    assert!(store.abandon_trade(trade.id).is_err());
    store.save_trade_premarket(trade.id, "Skipped after the open.").unwrap();
    assert_eq!(store.load().unwrap().trades[0].premarket, "Skipped after the open.");
    let saved: (f64, Option<f64>) = store.connection.query_row(
        "SELECT target_minimum, target_preferred FROM t_trade_calculated",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!(saved, (trade.target_minimum, trade.target_preferred));
}

#[test]
fn updates_saved_targets_with_trade_inputs()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: None,
        is_long: true,
        shares_buy: Some(2),
        shares_sell: None,
        price_buy: 12.0,
        price_sell: 0.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(1.0),
        tax_buy: Some(0.0),
        commission_sell: Some(1.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 0.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(11.25),
    };
    store.add_trade(trade.clone()).unwrap();
    let id = store.load().unwrap().trades[0].id;
    store.update_trade(id, NewTrade { price_buy: 14.0, stoploss_initial: Some(13.25), ..trade }).unwrap();
    let updated = &store.load().unwrap().trades[0];
    assert_eq!(updated.target_minimum, 15.0);
    assert_eq!(updated.target_preferred, Some(16.75));
}

#[test]
fn calculates_and_saves_trade_risks_when_closed()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let stoploss = calculate_stoploss_initial(
        12.0, 2, 0.25, 0.5, 0.0, 2, 0.25, 1.0, 1.0, 400.0, trade_type(true),
    );
    let open = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: None,
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 12.0,
        price_sell: 0.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.5),
        tax_buy: Some(0.25),
        commission_sell: Some(1.0),
        tax_sell: Some(0.25),
        cost_other: 0.0,
        risk_initial: 999.0,
        risk_percent_initial: Some(1.0),
        risk_percent_actual: None,
        trade_pool: Some(400.0),
        stoploss_initial: Some(stoploss),
    };
    store.add_trade(open).unwrap();
    let trade = &store.load().unwrap().trades[0];
    assert_eq!(trade.risk_initial, 4.0);
    assert_eq!(trade.risk_actual, None);
    assert_eq!(
        (trade.risk_percent_initial, trade.trade_pool),
        (Some(1.0), Some(400.0))
    );
    let linked_pool: (i64, f64) = store
        .connection
        .query_row(
            "SELECT t.pool_id, p.pool_value FROM t_trade t JOIN t_pool p ON p.pool_id = t.pool_id",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(linked_pool.1, 400.0);
    store
        .connection
        .execute("INSERT INTO t_pool(pool_value, pool_value_converted) VALUES (500, 500)", [])
        .unwrap();
    let id = trade.id;
    store
        .update_trade(
            id,
            NewTrade {
                product: "FDX".into(),
                date_buy: Some("2026-09-28".into()),
                date_sell: Some("2026-09-29".into()),
                is_long: true,
                shares_buy: Some(2),
                shares_sell: Some(2),
                price_buy: 12.0,
                price_sell: 8.0,
                exchange_rate_buy: 1.0,
                exchange_rate_sell: 1.0,
                commission_buy: Some(0.5),
                tax_buy: Some(0.25),
                commission_sell: Some(1.0),
                tax_sell: Some(0.25),
                cost_other: 0.0,
                risk_initial: 999.0,
                risk_percent_initial: Some(1.0),
                risk_percent_actual: None,
                trade_pool: Some(500.0),
                stoploss_initial: Some(stoploss),
            },
        )
        .unwrap();
    let trade = &store.load().unwrap().trades[0];
    assert_eq!(trade.risk_initial, 4.0);
    assert!((trade.risk_actual.unwrap() - 9.6).abs() < 1e-10);
    assert_eq!(trade.trade_pool, Some(linked_pool.1));
    let pool_id: i64 = store
        .connection
        .query_row("SELECT pool_id FROM t_trade", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pool_id, linked_pool.0);
    let saved: (f64, Option<f64>) = store
        .connection
        .query_row(
            "SELECT risk_initial, risk_actual FROM t_trade_calculated",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(saved.0, 4.0);
    assert!((saved.1.unwrap() - 9.6).abs() < 1e-10);
    let calculated_columns: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('t_trade_calculated') WHERE name IN ('risk_initial', 'risk_actual', 'risk_percent_initial', 'risk_percent_actual', 'stoploss_initial', 'stoploss_actual')",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(calculated_columns, 6);
}

#[test]
fn product_factor_changes_saved_trade_calculations_above_one()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.connection.execute(
        "UPDATE t_product SET tick = 0.5, tick_value = 10 WHERE name = 'FDX'", [],
    ).unwrap();
    let trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: Some("2026-09-29".into()),
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 12.0,
        price_sell: 14.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.0),
        tax_buy: Some(0.0),
        commission_sell: Some(0.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 0.0,
        risk_percent_initial: Some(1.0),
        risk_percent_actual: None,
        trade_pool: Some(400.0),
        stoploss_initial: Some(11.0),
    };
    store.add_trade(trade.clone()).unwrap();
    let saved = &store.load().unwrap().trades[0];
    assert_eq!(saved.risk_initial, 10.0);
    assert_eq!(saved.profit_loss, Some(20.0));
    assert_eq!(saved.target_minimum, 12.0);
    let first_id = saved.id;

    store.connection.execute(
        "UPDATE t_product SET tick = 0.25, tick_value = 2 WHERE name = 'FDX'", [],
    ).unwrap();
    store.add_trade(trade).unwrap();
    let journal = store.load().unwrap();
    let saved = journal.trades.iter().find(|saved| saved.id != first_id).unwrap();
    assert_eq!(saved.risk_initial, 2.0);
    assert_eq!(saved.profit_loss, Some(4.0));
}

#[test]
fn loads_latest_pool_value()
{
    let store = Store::open(Path::new(":memory:")).unwrap();
    assert_eq!(store.load().unwrap().pool_value_converted, Some(75000.0));

    store
        .connection
        .execute("INSERT INTO t_pool(pool_value, pool_value_converted) VALUES (?1, ?1)", [82500.5])
        .unwrap();
    assert_eq!(store.load().unwrap().pool_value_converted, Some(82500.5));

    store.connection.execute("DELETE FROM t_pool", []).unwrap();
    assert_eq!(store.load().unwrap().pool_value_converted, None);
}

#[test]
fn adds_market_and_uses_it_for_products()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    assert!(store.add_market(" ", "Exchange", "BE").is_err());
    assert!(store.add_market("XBRU", " ", "BE").is_err());

    store
        .add_market(" XBRU ", " Euronext Brussels ", " BE ")
        .unwrap();
    let journal = store.load().unwrap();
    let market = journal
        .markets
        .iter()
        .find(|market| market.code == "XBRU")
        .unwrap();
    assert_eq!(market.name, "Euronext Brussels");
    assert_eq!(market.country, "BE");

    store
        .add_product("BRU.cfd", "Brussels product", "EUR", "XBRU", 0.25, 12.5)
        .unwrap();
    let journal = store.load().unwrap();
    let product = journal.products.iter().find(|product| product.name == "BRU.cfd").unwrap();
    assert_eq!(product.market, "XBRU");
    assert_eq!(product.tick, 0.25);
    assert_eq!(product.tick_value, 12.5);
    assert!(store.add_product("BAD", "", "EUR", "XBRU", 0.0, 1.0).is_err());
    assert!(store.add_product("BAD", "", "EUR", "XBRU", 1.0, f64::NAN).is_err());
    assert!(store.add_market("XBRU", "Duplicate", "BE").is_err());
}

#[test]
fn profit_and_loss_totals_include_all_trade_costs()
{
    // Totals: sale proceeds after 2% tax, less purchase including 1% tax,
    // less 0.5 and 0.25 commissions, and 0.4 other cost.
    for (price_sell, expected_profit_loss, expected_total) in [
        (12.0, 4.0, 2.17),  // 23.52 - 20.2 - 0.75 - 0.4
        (8.0, -4.0, -5.67), // 15.68 - 20.2 - 0.75 - 0.4
    ]
    {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        store
            .add_trade(NewTrade {
                product: "FDX".into(),
                date_buy: Some("2026-09-28".into()),
                date_sell: Some("2026-09-29".into()),
                is_long: true,
                shares_buy: Some(2),
                shares_sell: Some(2),
                price_buy: 10.0,
                price_sell,
                exchange_rate_buy: 1.0,
                exchange_rate_sell: 1.0,
                commission_buy: Some(0.5),
                tax_buy: Some(1.0),
                commission_sell: Some(0.25),
                tax_sell: Some(2.0),
                cost_other: 0.4,
                risk_initial: 2.0,
                risk_percent_initial: Some(0.0),
                risk_percent_actual: None,
                trade_pool: None,
                stoploss_initial: Some(9.0),
            })
            .unwrap();

        let trade = &store.load().unwrap().trades[0];
        assert_eq!(trade.profit_loss, Some(expected_profit_loss));
        assert!((trade.profit_loss_total.unwrap() - expected_total).abs() < 1e-10);
    }
}

#[test]
fn persists_trade_relations()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let initial = store.load().unwrap();
    assert!(initial.trades.is_empty());
    assert!(initial.products.iter().any(|p| p.name == "FDX"));
    store
        .add_product("TEST.cfd", "Test contract", "EUR", "EUREX", 1.0, 1.0)
        .unwrap();
    store
        .add_trade(NewTrade {
            product: "TEST.cfd".into(),
            date_buy: Some("2026-09-28".into()),
            date_sell: Some("2026-09-29".into()),
            is_long: true,
            shares_buy: Some(2),
            shares_sell: Some(2),
            price_buy: 10.0,
            price_sell: 12.0,
            exchange_rate_buy: 1.0,
            exchange_rate_sell: 1.0,
            commission_buy: Some(0.5),
            tax_buy: Some(0.25),
            commission_sell: Some(1.5),
            tax_sell: Some(0.35),
            cost_other: 0.25,
            risk_initial: 2.0,
            risk_percent_initial: Some(0.0),
            risk_percent_actual: None,
            trade_pool: None,
            stoploss_initial: Some(9.0),
        })
        .unwrap();
    let journal = store.load().unwrap();
    assert_eq!(journal.trades[0].product, "TEST.cfd");
    assert_eq!(journal.trades[0].shares_buy, Some(2));
    assert!((journal.trades[0].profit_loss_total.unwrap() - 1.616).abs() < 1e-10);
    let saved_costs: (f64, f64, f64) = store
        .connection
        .query_row(
            "SELECT commission_buy, tax_buy, other FROM t_trade_cost",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(saved_costs, (0.5, 0.25, 0.25));
}

#[test]
fn closes_an_existing_trade_without_changing_its_id()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let open_trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: None,
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 10.0,
        price_sell: 11.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.5),
        tax_buy: Some(0.25),
        commission_sell: Some(0.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 2.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(9.0),
    };
    store.add_trade(open_trade).unwrap();
    let id = store.load().unwrap().trades[0].id;
    assert_eq!(store.load().unwrap().trades[0].price_sell, 11.0);
    assert_eq!(store.load().unwrap().trades[0].profit_loss, None);
    store
        .update_trade(
            id,
            NewTrade {
                product: "FDX".into(),
                date_buy: Some("2026-09-28".into()),
                date_sell: Some("2026-09-30".into()),
                is_long: true,
                shares_buy: Some(2),
                shares_sell: Some(2),
                price_buy: 10.0,
                price_sell: 12.0,
                exchange_rate_buy: 1.0,
                exchange_rate_sell: 1.0,
                commission_buy: Some(0.5),
                tax_buy: Some(0.25),
                commission_sell: Some(1.0),
                tax_sell: Some(0.25),
                cost_other: 0.4,
                risk_initial: 2.0,
                risk_percent_initial: Some(0.0),
                risk_percent_actual: None,
                trade_pool: None,
                stoploss_initial: Some(9.0),
            },
        )
        .unwrap();
    let journal = store.load().unwrap();
    assert_eq!(journal.trades.len(), 1);
    assert_eq!(journal.trades[0].id, id);
    assert_eq!(journal.trades[0].date_sell.as_deref(), Some("2026-09-30"));
    assert_eq!(journal.trades[0].price_sell, 12.0);
    assert_eq!(journal.trades[0].cost_other, 0.4);
    assert_eq!(journal.trades[0].profit_loss, Some(4.0));
    let pool_after_close = journal.pool_value_converted;
    assert!(pool_after_close.unwrap() > 75000.0);
    let closed_trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: Some("2026-09-30".into()),
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 10.0,
        price_sell: 12.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.5),
        tax_buy: Some(0.25),
        commission_sell: Some(1.0),
        tax_sell: Some(0.25),
        cost_other: 0.4,
        risk_initial: 2.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(9.0),
    };
    assert!(store.update_trade(id, closed_trade).is_err());
    assert!(store.abandon_trade(id).is_err());
    assert_eq!(store.load().unwrap().pool_value_converted, pool_after_close);
}

#[test]
fn stores_short_trade()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let stoploss = calculate_stoploss_initial(
        12.0, 2, 0.1, 0.2, 10.0, 2, 0.1, 0.3,
        1.5 / 75000.0 * 100.0, 75000.0, trade_type(false),
    );
    let trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: Some("2026-09-29".into()),
        is_long: false,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 12.0,
        price_sell: 10.0,
        exchange_rate_buy: 1.2,
        exchange_rate_sell: 1.1,
        commission_buy: Some(0.2),
        tax_buy: Some(0.1),
        commission_sell: Some(0.3),
        tax_sell: Some(0.1),
        cost_other: 0.2,
        risk_initial: 1.5,
        risk_percent_initial: Some(1.5 / 75000.0 * 100.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(stoploss),
    };
    store.add_trade(trade).unwrap();
    let journal = store.load().unwrap();
    assert_eq!(super::trade_entry_date(&journal.trades[0]), "2026-09-29");
    assert_eq!((journal.trades[0].profit_loss.unwrap()), -4.0);
    assert_eq!((journal.trades[0].profit_loss_converted.unwrap()), -4.8);
    assert_eq!((journal.trades[0].profit_loss_total.unwrap()), -4.743999999999998);
    assert_eq!((journal.trades[0].profit_loss_total_converted.unwrap()), -5.692799999999997);
    assert!((journal.trades[0].risk_initial - 1.5).abs() < 1e-10);
    assert!((journal.trades[0].r_multiple().unwrap() - (-4.0 / 1.5)).abs() < 1e-10);
}

#[test]
fn short_trade_can_open_without_buy_details_and_close_later()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut trade = NewTrade {
        product: "FDX".into(),
        date_buy: None,
        date_sell: Some("2026-09-28".into()),
        is_long: false,
        shares_buy: None,
        shares_sell: Some(2),
        price_buy: 0.0,
        price_sell: 10.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: None,
        tax_buy: None,
        commission_sell: Some(0.3),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 0.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(11.0),
    };
    store.add_trade(trade.clone()).unwrap();
    let open = store.load().unwrap();
    let id = open.trades[0].id;
    assert_eq!(open.trades[0].date_buy, None);
    assert_eq!(open.trades[0].shares_buy, None);
    assert_eq!(open.trades[0].commission_buy, None);
    assert_eq!(open.trades[0].tax_buy, None);
    assert_eq!(open.trades[0].profit_loss, None);

    trade.date_buy = Some("2026-09-29".into());
    trade.shares_buy = Some(2);
    trade.price_buy = 9.0;
    trade.commission_buy = Some(0.2);
    trade.tax_buy = Some(0.0);
    store.update_trade(id, trade).unwrap();
    let closed = store.load().unwrap();
    assert_eq!(closed.trades[0].id, id);
    assert!(closed.trades[0].profit_loss.is_some());
}

#[test]
fn a_losing_trade_reduces_the_pool_only_when_closed()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: None,
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 12.0,
        price_sell: 10.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.0),
        tax_buy: Some(0.0),
        commission_sell: Some(0.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 2.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(11.0),
    };
    store.add_trade(trade).unwrap();
    assert_eq!(store.load().unwrap().pool_value_converted, Some(75000.0));
    let id = store.load().unwrap().trades[0].id;
    store
        .update_trade(
            id,
            NewTrade {
                product: "FDX".into(),
                date_buy: Some("2026-09-28".into()),
                date_sell: Some("2026-09-29".into()),
                is_long: true,
                shares_buy: Some(2),
                shares_sell: Some(2),
                price_buy: 12.0,
                price_sell: 10.0,
                exchange_rate_buy: 1.0,
                exchange_rate_sell: 1.0,
                commission_buy: Some(0.0),
                tax_buy: Some(0.0),
                commission_sell: Some(0.0),
                tax_sell: Some(0.0),
                cost_other: 0.0,
                risk_initial: 2.0,
                risk_percent_initial: Some(0.0),
                risk_percent_actual: None,
                trade_pool: None,
                stoploss_initial: Some(11.0),
            },
        )
        .unwrap();
    assert_eq!(store.load().unwrap().trades[0].profit_loss, Some(-4.0));
    assert_eq!(store.load().unwrap().pool_value_converted, Some(74996.0));
    let count: i64 = store
        .connection
        .query_row("SELECT COUNT(*) FROM t_pool", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 4);
}

#[test]
fn stores_exchange_rates()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store
        .add_trade(NewTrade {
            product: "FDX".into(),
            date_buy: Some("2026-09-28".into()),
            date_sell: None,
            is_long: true,
            shares_buy: Some(2),
            shares_sell: Some(2),
            price_buy: 10.0,
            price_sell: 0.0,
            exchange_rate_buy: 1.2,
            exchange_rate_sell: 1.0,
            commission_buy: Some(0.1),
            tax_buy: Some(0.0),
            commission_sell: Some(0.2),
            tax_sell: Some(0.0),
            cost_other: 0.0,
            risk_initial: 1.2,
            risk_percent_initial: Some(0.0),
            risk_percent_actual: None,
            trade_pool: None,
            stoploss_initial: Some(9.5),
        })
        .unwrap();
    let id = store.load().unwrap().trades[0].id;
    store
        .update_trade(
            id,
            NewTrade {
                product: "FDX".into(),
                date_buy: Some("2026-09-28".into()),
                date_sell: Some("2026-09-29".into()),
                is_long: true,
                shares_buy: Some(2),
                shares_sell: Some(2),
                price_buy: 10.0,
                price_sell: 12.0,
                exchange_rate_buy: 1.2,
                exchange_rate_sell: 1.1,
                commission_buy: Some(0.1),
                tax_buy: Some(0.0),
                commission_sell: Some(0.2),
                tax_sell: Some(0.0),
                cost_other: 0.0,
                risk_initial: 1.2,
                risk_percent_initial: Some(0.0),
                risk_percent_actual: None,
                trade_pool: None,
                stoploss_initial: Some(9.5),
            },
        )
        .unwrap();
    let journal = store.load().unwrap();
    assert_eq!(
        (
            journal.trades[0].exchange_rate_buy,
            journal.trades[0].exchange_rate_sell
        ),
        (1.2, 1.1)
    );
    assert!((journal.trades[0].profit_loss.unwrap() - 4.0).abs() < 1e-10);
    assert!((journal.trades[0].profit_loss_converted.unwrap() - 4.4).abs() < 1e-10);
    assert!((journal.trades[0].r_multiple().unwrap() - 4.0 / 1.2).abs() < 1e-10);
    assert!((journal.pool_value_converted.unwrap()
        - journal.trades[0].trade_pool_converted.unwrap()
        - journal.trades[0].profit_loss_total_converted.unwrap()).abs() < 1e-10);
}

#[test]
fn new_trade_preserves_converted_pool_after_profit_and_exchange_rate_change()
{
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let closed_trade = NewTrade {
        product: "FDX".into(),
        date_buy: Some("2026-09-28".into()),
        date_sell: Some("2026-09-29".into()),
        is_long: true,
        shares_buy: Some(2),
        shares_sell: Some(2),
        price_buy: 10.0,
        price_sell: 12.0,
        exchange_rate_buy: 1.0,
        exchange_rate_sell: 1.0,
        commission_buy: Some(0.0),
        tax_buy: Some(0.0),
        commission_sell: Some(0.0),
        tax_sell: Some(0.0),
        cost_other: 0.0,
        risk_initial: 2.0,
        risk_percent_initial: Some(0.0),
        risk_percent_actual: None,
        trade_pool: None,
        stoploss_initial: Some(9.0),
    };
    store.add_trade(closed_trade.clone()).unwrap();
    assert_eq!(store.load().unwrap().pool_value_converted, Some(75004.0));

    store.add_trade(NewTrade {
        date_sell: None,
        price_sell: 0.0,
        exchange_rate_buy: 2.0,
        ..closed_trade
    }).unwrap();

    let journal = store.load().unwrap();
    assert_eq!(journal.pool_value_converted, Some(75004.0));
    assert_eq!(journal.trades[1].trade_pool_converted, Some(75004.0));
    assert_eq!(journal.trades[1].trade_pool, Some(37502.0));
}

#[test]
fn date_range_accepts_open_ends_and_rejects_invalid_ranges()
{
    assert!(super::validate_date_range("", "").is_ok());
    assert!(super::validate_date_range("2026-09-28", "").is_ok());
    assert!(super::validate_date_range("", "2026-09-28").is_ok());
    assert!(super::validate_date_range("2026-09-28", "2026-09-28").is_ok());
    assert!(super::validate_date_range("2026-09-29", "2026-09-28").is_err());
    assert!(super::validate_date_range("2026-02-30", "").is_err());
    assert!(super::date_in_range(
        "2026-09-28",
        "2026-09-28",
        "2026-09-28"
    ));
    assert!(!super::date_in_range("2026-09-27", "2026-09-28", ""));
    assert!(!super::date_in_range("2026-09-29", "", "2026-09-28"));
}

#[test]
fn uses_xdg_config_home_when_absolute()
{
    let config = std::env::temp_dir().join("xdg-config");
    let home = std::env::temp_dir().join("home");
    let path = database_path_from(None, Some(config.clone()), Some(home)).unwrap();
    assert_eq!(path, config.join("capitalcommander/capitalcommander.sqlite3"));
}

#[test]
fn defaults_to_home_config_for_empty_or_relative_xdg_config_home()
{
    let home = std::env::temp_dir().join("home");
    let expected = home.join(".config/capitalcommander/capitalcommander.sqlite3");
    for config in [None, Some(PathBuf::new()), Some(PathBuf::from("relative/config"))]
    {
        assert_eq!(database_path_from(None, config, Some(home.clone())).unwrap(), expected);
    }
}

#[test]
fn explicit_database_path_takes_precedence()
{
    let requested = PathBuf::from("journal.sqlite3");
    assert_eq!(database_path_from(Some(requested.clone()), None, None).unwrap(), requested);
}
