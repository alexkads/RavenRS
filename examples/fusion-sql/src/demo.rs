//! A window with made-up data, so the interface can be seen without a Fusion account.

use std::time::Duration;

use ravenrs::prelude::*;

use crate::app::App;
use crate::model::Output;
use crate::oracle::SqlResult;
use crate::store::{Connection, Favorite, HistoryEntry, Store};
use crate::text::build_grid;

const DEMO_SQL: &str = "-- Notas de fornecedor aguardando pagamento (OU Brasil)\n\
select ai.invoice_id, ai.invoice_num, s.vendor_name,\n\
       ai.invoice_date, ai.invoice_amount, ai.invoice_currency_code,\n\
       ai.payment_status_flag, ai.invoice_type_lookup_code as status\n\
  from ap_invoices_all ai\n\
  join ap_suppliers s on s.vendor_id = ai.vendor_id\n\
 where ai.org_id = 204\n\
   and ai.payment_status_flag = 'N'\n\
 order by ai.invoice_date desc;";

pub fn demo() -> App {
    let path = std::env::temp_dir().join("raven-fusion-sql-demo.json");
    let mut store = Store::at(path);
    store.data.connections = vec![
        Connection {
            name: "EBS DEV".to_owned(),
            url: "https://ebsdev.example.com".to_owned(),
            username: "apps@ebsdev".to_owned(),
            sso: false,
            password: Some("demo".to_owned()),
            token: None,
        },
        Connection {
            name: "EBS PROD".to_owned(),
            url: "https://ebsprod.example.com".to_owned(),
            username: "apps@ebsprod".to_owned(),
            sso: false,
            password: Some("demo".to_owned()),
            token: None,
        },
    ];
    store.data.active = Some("EBS DEV".to_owned());
    store.data.favorites = vec![
        Favorite { name: "Notas pendentes".to_owned(), sql: DEMO_SQL.to_owned() },
        Favorite {
            name: "Fornecedores".to_owned(),
            sql: "select vendor_id, vendor_name from ap_suppliers order by vendor_name".to_owned(),
        },
    ];
    store.data.history = vec![
        HistoryEntry {
            sql: DEMO_SQL.to_owned(),
            connection: "EBS DEV".to_owned(),
            rows: 14,
            seconds: 0.182,
            date: "2026-11-30 18:00:00 UTC".to_owned(),
            status: "success".to_owned(),
            error: None,
        },
        HistoryEntry {
            sql: "select * from gl_ledgers".to_owned(),
            connection: "EBS DEV".to_owned(),
            rows: 6,
            seconds: 0.094,
            date: "2026-11-30 17:58:00 UTC".to_owned(),
            status: "success".to_owned(),
            error: None,
        },
    ];

    let app = App::from_store(store);
    if let Some(tab) = app.hub.active_tab() {
        tab.title.set("notas_pendentes.sql".to_owned());
        tab.sql.set(DEMO_SQL.to_owned());
        tab.connection.set(Some("EBS DEV".to_owned()));
        let result = demo_result();
        let count = result.rows.len();
        let millis = result.elapsed.as_millis();
        let (columns, rows) = build_grid(&result);
        *tab.output.borrow_mut() = Some(Output { data: GridData::new(rows), columns, rows: count, millis });
        tab.note.set(format!("{count} linhas em {millis} ms"));
    }
    app.pinned.set(vec!["AP_INVOICES_ALL".to_owned(), "AP_SUPPLIERS".to_owned()]);
    app.expanded.set(vec!["AP_INVOICES_ALL".to_owned()]);
    app.hub.status.set("Modo demonstração — dados de exemplo".to_owned());
    app
}

fn demo_result() -> SqlResult {
    let columns =
        ["INVOICE_ID", "INVOICE_NUM", "VENDOR_NAME", "INVOICE_DATE", "INVOICE_AMOUNT", "MOEDA", "STATUS"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
    let rows = vec![
        ["1048211", "NF-000912", "Transportes Rio Claro Ltda", "28/11/2026", "18450.00", "BRL", "APPROVED"],
        [
            "1048207",
            "NF-004517",
            "Metalúrgica Vale Azul S.A.",
            "27/11/2026",
            "92310.75",
            "BRL",
            "NEEDS REAPPROVAL",
        ],
        ["1048199", "NF-128833", "Papelaria Central ME", "27/11/2026", "1209.40", "BRL", "APPROVED"],
        ["1048190", "INV-2026-311", "Northwind Software Inc.", "26/11/2026", "12000.00", "USD", "REQUIRED"],
        ["1048184", "NF-000377", "Energia Serra Verde", "25/11/2026", "47880.12", "BRL", "APPROVED"],
        ["1048172", "NF-055120", "Agro Cerrado Insumos", "24/11/2026", "6530.00", "BRL", "CANCELLED"],
        ["1048166", "NF-002981", "Química Litoral Ltda", "24/11/2026", "33075.90", "BRL", "APPROVED"],
        ["1048151", "NF-771004", "Telecom Paulista S.A.", "22/11/2026", "4912.33", "BRL", "APPROVED"],
        [
            "1048147",
            "NF-000058",
            "Consultoria Andrade & Lima",
            "21/11/2026",
            "27500.00",
            "BRL",
            "NEEDS REAPPROVAL",
        ],
        ["1048139", "NF-310276", "Embalagens Sul Pack", "20/11/2026", "8744.60", "BRL", "APPROVED"],
        ["1048126", "NF-090011", "Logística Horizonte", "19/11/2026", "15260.00", "BRL", ""],
        ["1048118", "NF-004480", "Metalúrgica Vale Azul S.A.", "18/11/2026", "61002.18", "BRL", "APPROVED"],
        ["1048104", "NF-000913", "Transportes Rio Claro Ltda", "17/11/2026", "9870.00", "BRL", "APPROVED"],
        ["1048097", "NF-128700", "Papelaria Central ME", "15/11/2026", "742.15", "BRL", "APPROVED"],
    ]
    .into_iter()
    .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
    .collect();
    SqlResult { columns, rows, elapsed: Duration::from_millis(182) }
}
