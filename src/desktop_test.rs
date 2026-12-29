//! Exercise the same WebKit page and Rust bridge as the installed app.
use super::*;

use gtk::gio;
use std::time::Duration;
use webkit6::{SnapshotOptions, SnapshotRegion};

async fn evaluate(web: &WebView, script: &str) -> String {
    web.evaluate_javascript_future(script, None, None)
        .await
        .unwrap_or_else(|e| panic!("Script failed: {script} ({e})"))
        .to_str()
        .to_string()
}

async fn wait_for(web: &WebView, condition: &str) {
    for _ in 0..100 {
        glib::timeout_future(Duration::from_millis(60)).await;
        if evaluate(web, condition).await == "true" {
            return;
        }
    }
    panic!(
        "Waiting for {condition}: {}",
        evaluate(web, "document.body.innerText").await
    );
}

/// Run only within the disposable keyring test session on the main GTK thread.
pub fn desktop_workflow() {
    harden().unwrap();
    use rustix::process::{self, DumpableBehavior, Resource};
    assert_eq!(process::getrlimit(Resource::Core).maximum, Some(0));
    assert_eq!(
        process::dumpable_behavior().unwrap(),
        DumpableBehavior::NotDumpable
    );
    gtk::init().unwrap();
    let app = Application::builder()
        .application_id("io.ledgerahead.Fixture")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let window = ApplicationWindow::builder()
        .application(&app)
        .default_width(1200)
        .default_height(850)
        .build();
    let session = Session::attach(&window, dir.path().into());
    assert_eq!(
        std::env::var("LEDGERAHEAD_TEST_BUS").unwrap(),
        std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap()
    );
    session.lock();
    window.present();
    let workflow = async {
        assert!(session.request(json!({"action":"get"})).await.is_err());
        unlock(&window, true).await;
        let web = dashboard(&window).unwrap();
        wait_for(&web, "!!document.querySelector('main [data-do=banks]')").await;
        // Exercise the linked-account UI without a network call or a real bank.
        evaluate(&web, r#"window.realBridge = window.ledgerahead;
            window.ledgerahead = async request => (window.fixtureRequest = request, {
                env:"sandbox", ready:true, selected:"bank", income:[], deposits:[], expenses:[], manualExpenses:[],
                link:true,linkKind:request.action === "link" ? "new" : "select",linkName:request.name || "Fixture",
                items:[{id:"i",name:"Fixture",updated:Date.now()}],
                payments:[
                  {account:"visa",card:true,date:"2025-05-12",amount:12345,reversal:false,description:"Payment"},
                  {account:"bank",card:false,date:"2025-05-13",amount:12345,reversal:false,description:"ACH debit"}
                ],
                banks:[{id:"bank",linked:true,name:"Checking",available:50000,updated:Date.now()}],
                savings:[{id:"rain",linked:true,name:request.action === "rename" && request.id === "rain" ? request.name : "Rainy Day",current:45678,updated:Date.now()}],
                cards:[{id:"visa",name:"Test Visa",linked:true,paid:0,review:true,updated:Date.now()}]
            });
            document.querySelector('[data-do=accounts]').click();true"#).await;
        wait_for(&web, "!!document.querySelector('[data-do=settings]')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=settings]').click();true",
        )
        .await;
        wait_for(&web, "document.body.innerText.includes('Rainy Day') && document.body.innerText.includes('$456.78') && !!document.querySelector('[data-do=chooseAccounts]')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=payments][data-id=visa]').click();true",
        )
        .await;
        wait_for(&web, "document.querySelectorAll('.payment-record').length === 1 && document.querySelector('.payment-log').innerText.includes('Possible match · Checking') && document.querySelector('.payment-latest').innerText.includes('$123.45')").await;
        check_selects(&web, "payment-scope").await;
        evaluate(&web, "const scope = document.querySelector('#payment-scope'); scope.value='checking';scope.onchange();true").await;
        wait_for(&web,"document.querySelector('.payment-record').innerText.includes('ACH debit') && document.querySelector('.payment-record').innerText.includes('Test Visa')").await;
        evaluate(&web, "document.querySelector('#close').click();true").await;
        wait_for(&web, "document.body.innerText.includes('Connect another bank') && document.body.innerText.includes('Choose accounts · Fixture')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=connect]').click();true",
        )
        .await;
        check_selects(&web, "product").await;
        evaluate(
            &web,
            r#"const connectForm = document.querySelector('dialog[open] form');
            connectForm.elements.name.value = 'Second Bank';
            connectForm.requestSubmit();true"#,
        )
        .await;
        wait_for(
            &web,
            "!!document.querySelector('dialog[open] button[value=yes]')",
        )
        .await;
        evaluate(
            &web,
            "document.querySelector('dialog[open] button[value=yes]').click();true",
        )
        .await;
        wait_for(&web, "window.fixtureRequest.replacePending && !window.fixtureRequest.id && document.body.innerText.includes('Connect a new bank · Second Bank')").await;
        wait_for(&web, "document.querySelectorAll('[data-do=rename]').length === 3 && !!document.querySelector('[data-do=renameConnection]')").await;
        evaluate(
            &web,
            r#"document.querySelector('[data-do=rename][data-id=rain]').click();
            const renameForm = document.querySelector('dialog[open] form');
            renameForm.elements.nickname.value = 'Emergency fund';
            renameForm.requestSubmit();true"#,
        )
        .await;
        wait_for(&web, "document.body.innerText.includes('Emergency fund') && !document.querySelector('dialog[open]')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=overview]').click();true",
        )
        .await;
        wait_for(&web, "document.body.innerText.includes('Due date missing.') && document.body.innerText.includes('Statement balance missing.')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=cards][data-id=visa]').click();true",
        )
        .await;
        wait_for(
            &web,
            "document.querySelector('dialog[open]')?.innerText.includes('Cannot detect payments')",
        )
        .await;
        evaluate(
            &web,
            r#"const verifyForm = document.querySelector('dialog[open] form');
            verifyForm.elements.due.value = '2030-01-31';
            verifyForm.requestSubmit();true"#,
        )
        .await;
        wait_for(&web, "window.fixtureRequest.override?.dueDay === 31 && !document.querySelector('dialog[open]')").await;
        evaluate(&web, "window.ledgerahead = window.realBridge;true").await;
        web.load_html(&page(), Some(ORIGIN));
        wait_for(&web, "!!document.querySelector('main [data-do=banks]') && !document.body.innerText.includes('Rainy Day')").await;
        evaluate(
            &web,
            r#"window.entry=(type,fields)=>{
          if (!document.querySelector('dialog[open]')) document.querySelector('main [data-do='+type+']').click();
          const form=document.querySelector('dialog[open] form');
          for(const [key,value] of Object.entries(fields)) form.elements[key].value=value;
          form.requestSubmit()
        };entry('banks',{name:'Test Bank',available:1200});true"#,
        )
        .await;
        wait_for(&web,"document.body.innerText.includes('Test Bank') && !document.querySelector('dialog[open]')").await;
        evaluate(&web,r#"entry('cards',{name:'Test Card',current:520,statement:500,paid:100,due:new Date(Date.now()+432000000).toISOString().slice(0,10)});true"#).await;
        wait_for(&web, "document.body.innerText.includes('$800.00')").await;
        evaluate(
            &web,
            "document.querySelector('main [data-do=income]').click();true",
        )
        .await;
        check_selects(&web, "repeat,bank").await;
        evaluate(&web,r#"entry('income',{name:'Salary',value:400,date:new Date(Date.now()+172800000).toISOString().slice(0,10)});true"#).await;
        wait_for(&web, "document.body.innerText.includes('Salary')").await;
        evaluate(&web,r#"document.querySelector('[data-do=insights]').click();document.querySelector('main [data-do=manualExpenses]').click();true"#).await;
        check_selects(&web, "account,category").await;
        evaluate(
            &web,
            r#"entry('manualExpenses',{name:'Cafe',value:7.50});true"#,
        )
        .await;
        wait_for(
            &web,
            "document.querySelector('#ledger')?.innerText.includes('Cafe')",
        )
        .await;
        check_selects(&web, "review-account").await;
        evaluate(
            &web,
            r#"entry('manualExpenses',{name:'Cafe',value:7.50});true"#,
        )
        .await;
        wait_for(
            &web,
            "document.querySelector('.review details')?.innerText.includes('Possible duplicate')",
        )
        .await;
        evaluate(
            &web,
            "document.querySelector('.review summary').click();true",
        )
        .await;
        wait_for(
            &web,
            "document.querySelectorAll('.review details[open] .row').length === 2",
        )
        .await;
        evaluate(&web, "const filter = document.querySelector('#review-account');filter.selectedIndex=1;filter.dispatchEvent(new Event('change'));true").await;
        wait_for(&web, "!document.querySelector('.review details') && document.querySelector('#resultCount').textContent === '0'").await;
        evaluate(&web, "const all = document.querySelector('#review-account');all.selectedIndex=0;all.dispatchEvent(new Event('change'));true").await;
        wait_for(
            &web,
            "document.querySelector('#resultCount').textContent === '2'",
        )
        .await;
        evaluate(
            &web,
            "document.querySelector('#ledger [data-do=classify]').click();true",
        )
        .await;
        check_selects(&web, "kind,scope").await;
        evaluate(&web, "const classifyForm=document.querySelector('dialog[open] form');classifyForm.elements.kind.value='Utilities';classifyForm.elements.scope.value='all';classifyForm.requestSubmit();true").await;
        wait_for(&web,"document.querySelector('.required')?.innerText.includes('$15.00') && document.querySelector('.review').innerText.includes('Possible duplicate')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=plan]').click();true",
        )
        .await;
        check_selects(&web, "source").await;
        evaluate(&web, "const goal=document.querySelector('#goal');goal.elements.amount.value='2000';goal.elements.destination.value='Test fund';goal.requestSubmit();true").await;
        wait_for(&web,"document.querySelector('#plan-status')?.innerText==='Saved' && document.querySelector('#projection').innerText.includes('Test fund')").await;
        web.load_html(&page(), Some(ORIGIN));
        wait_for(&web,"document.body.innerText.includes('Salary') && document.body.innerText.includes('Test Card')").await;
        wait_for(&web, "document.querySelector('#mode').textContent === 'Sandbox' && !document.querySelector('[data-do=switch]')").await;
        if let Some(path) = std::env::var_os("LEDGERAHEAD_TEST_IMAGE") {
            glib::timeout_future(Duration::from_millis(240)).await;
            web.snapshot_future(SnapshotRegion::FullDocument, SnapshotOptions::empty())
                .await
                .unwrap()
                .save_to_png(path)
                .unwrap();
        }
        evaluate(
            &web,
            "document.querySelector('[data-do=insights]').click();true",
        )
        .await;
        wait_for(&web, "!!document.querySelector('#ledger tbody tr')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=accounts]').click();true",
        )
        .await;
        wait_for(&web, "!!document.querySelector('[data-do=settings]')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=settings]').click();true",
        )
        .await;
        let dialog = wait_widget(|| settings_form(&window)).await;
        wait_widget(|| dialog.is_mapped().then_some(())).await;
        assert!(window.is_mapped());
        assert_eq!(
            evaluate(
                &web,
                "document.querySelectorAll('input[type=password]').length"
            )
            .await,
            "0"
        );
        let fields = dialog.observe_children();
        let timeout = fields
            .iter::<glib::Object>()
            .flatten()
            .find_map(|w| w.downcast::<gtk::DropDown>().ok())
            .unwrap();
        assert_eq!(crate::vault::LOCK_MINUTES[timeout.selected() as usize], 15);
        for menu in fields
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|w| w.downcast::<gtk::DropDown>().ok())
        {
            check_menu(&menu).await;
        }
        timeout.set_selected(4);
        let entries: Vec<_> = fields
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|w| w.downcast::<gtk::PasswordEntry>().ok())
            .collect();
        assert_eq!(entries.len(), 2);
        entries[0].set_text("fixture-client");
        entries[1].set_text("fixture-secret");
        let save = dialog
            .last_child()
            .unwrap()
            .last_child()
            .and_downcast::<gtk::Button>()
            .unwrap();
        save.emit_clicked();
        wait_for(&web, "!!document.querySelector('[data-do=connect]')").await;
        assert!(entries.iter().all(|e| e.text().is_empty()));
        assert_eq!(
            evaluate(
                &web,
                "document.documentElement.outerHTML.includes('fixture-secret')"
            )
            .await,
            "false"
        );
        evaluate(
            &web,
            "setTimeout(()=>document.querySelector('[data-do=lock]').click(),50);true",
        )
        .await;
        wait_widget(|| window.child().and_downcast::<gtk::Box>()).await;
        assert!(session.request(json!({"action":"get"})).await.is_err());
        {
            unlock(&window, false).await;
            let reopened = dashboard(&window).unwrap();
            wait_for(&reopened, "document.body.innerText.includes('Test Card')").await;
            evaluate(&reopened,"document.querySelector('[data-do=accounts]').click();document.querySelector('[data-do=settings]').click();true").await;
            let overlay = wait_widget(|| settings_form(&window)).await;
            let saved = overlay
                .observe_children()
                .iter::<glib::Object>()
                .flatten()
                .find_map(|w| w.downcast::<gtk::DropDown>().ok())
                .unwrap();
            assert_eq!(crate::vault::LOCK_MINUTES[saved.selected() as usize], 30);
            WidgetExt::activate_action(&window, "win.lock", None).unwrap();
            wait_widget(|| window.child().and_downcast::<gtk::Box>()).await;
            assert!(!overlay.is_mapped());
            glib::timeout_future(Duration::from_millis(100)).await;
            unlock(&window, false).await;
            let reopened = dashboard(&window).unwrap();
            wait_for(&reopened, "document.body.innerText.includes('Test Card')").await;
            session.arm(Duration::from_millis(100));
            wait_widget(|| window.child().and_downcast::<gtk::Box>()).await;
            assert!(session.request(json!({"action":"get"})).await.is_err());
        }
    };
    glib::MainContext::default().block_on(workflow);
    window.close();
    glib::MainContext::default().block_on(glib::timeout_future(Duration::from_millis(100)));
    println!("Native desktop workflow passed");
}

async fn wait_widget<T>(get: impl Fn() -> Option<T>) -> T {
    for _ in 0..200 {
        if let Some(value) = get() {
            return value;
        }
        glib::timeout_future(Duration::from_millis(40)).await;
    }
    panic!(
        "Expected native widget did not appear: {}",
        std::any::type_name::<T>()
    );
}

async fn unlock(window: &ApplicationWindow, setup: bool) {
    let form = window.child().and_downcast::<gtk::Box>().unwrap();
    let mut entries = 0;
    for widget in form.observe_children().iter::<glib::Object>().flatten() {
        if let Some(field) = widget.downcast_ref::<gtk::PasswordEntry>()
            && field.is_visible()
        {
            field.set_text("fictional phrase for test only");
            entries += 1;
        }
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            button.emit_clicked();
        }
    }
    assert_eq!(entries, if setup { 2 } else { 1 });
    wait_widget(|| dashboard(window)).await;
}

fn dashboard(window: &ApplicationWindow) -> Option<WebView> {
    window
        .child()
        .and_downcast::<gtk::Stack>()?
        .visible_child()
        .and_downcast()
}

fn settings_form(window: &ApplicationWindow) -> Option<gtk::Box> {
    window
        .child()
        .and_downcast::<gtk::Stack>()?
        .visible_child()
        .and_downcast::<gtk::ScrolledWindow>()?
        .child()
        .and_downcast::<gtk::Viewport>()?
        .child()
        .and_downcast()
}

async fn check_menu(menu: &gtk::DropDown) {
    let toggle = menu
        .first_child()
        .and_downcast::<gtk::ToggleButton>()
        .unwrap();
    wait_widget(|| toggle.is_mapped().then_some(())).await;
    toggle.set_active(true);
    let popup = wait_widget(|| {
        menu.observe_children()
            .iter::<glib::Object>()
            .flatten()
            .find_map(|w| w.downcast::<gtk::Popover>().ok())
            .filter(|p| p.is_mapped())
    })
    .await;
    glib::timeout_future(Duration::from_millis(250)).await;
    let mut pending = vec![popup.upcast::<gtk::Widget>()];
    let mut count = 0;
    while let Some(w) = pending.pop() {
        if w.is_mapped() && w.is::<gtk::Label>() {
            let color = w.color();
            assert!(
                color.red() > 0.94 && color.green() > 0.94 && color.blue() > 0.94,
                "unexpected menu text color {color}"
            );
            count += 1;
        }
        pending.extend(
            w.observe_children()
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|v| v.downcast::<gtk::Widget>().ok()),
        );
    }
    assert!(count >= 2);
    toggle.set_active(false);
}

async fn check_selects(web: &WebView, expected: &str) {
    let fields = evaluate(web, r#"(() => {
        const fields = [...document.querySelectorAll(document.querySelector("dialog[open]") ? "dialog[open] select" : '#review-account, #goal select')];
        for (const field of fields) {
            for (const node of [field, ...field.options]) {
                const css = getComputedStyle(node);
                const bg = node.matches("option:checked") ? "rgb(8, 102, 83)" : "rgb(32, 51, 61)";
                if (css.color !== "rgb(255, 255, 255)" || css.backgroundColor !== bg ||
                    parseFloat(css.fontSize) < 15 || css.opacity !== "1") {
                    return [field.name || field.id, css.color, css.backgroundColor, css.fontSize, css.opacity].join(" ");
                }
            }
        }
        return fields.map(field => field.name || field.id).join(",");
    })()"#).await;
    assert_eq!(fields, expected);
}
