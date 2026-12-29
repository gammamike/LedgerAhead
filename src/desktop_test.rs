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
        let web = window.child().and_downcast::<WebView>().unwrap();
        wait_for(&web, "!!document.querySelector('main [data-do=banks]')").await;
        evaluate(
            &web,
            r#"window.entry=(type,fields)=>{
          document.querySelector('main [data-do='+type+']').click();
          const form=document.querySelector('dialog[open] form');
          for(const [key,value] of Object.entries(fields)) form.elements[key].value=value;
          form.requestSubmit()
        };entry('banks',{name:'Test Bank',available:1200});true"#,
        )
        .await;
        wait_for(&web,"document.body.innerText.includes('Test Bank') && !document.querySelector('dialog[open]')").await;
        evaluate(&web,r#"entry('cards',{name:'Test Card',current:520,statement:500,paid:100,due:new Date(Date.now()+432000000).toISOString().slice(0,10)});true"#).await;
        wait_for(&web, "document.body.innerText.includes('$800.00')").await;
        evaluate(&web,r#"entry('income',{name:'Salary',value:400,date:new Date(Date.now()+172800000).toISOString().slice(0,10)});true"#).await;
        wait_for(&web, "document.body.innerText.includes('Salary')").await;
        evaluate(&web,r#"document.querySelector('[data-do=insights]').click();entry('manualExpenses',{name:'Cafe',value:7.50});true"#).await;
        wait_for(
            &web,
            "document.querySelector('#ledger')?.innerText.includes('Cafe')",
        )
        .await;
        web.load_html(&page(), Some(ORIGIN));
        wait_for(&web,"document.body.innerText.includes('Salary') && document.body.innerText.includes('Test Card')").await;
        evaluate(&web, "document.querySelector('#mode').click();true").await;
        wait_for(&web, "document.body.innerText.includes('American Express')").await;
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
        evaluate(&web, "document.querySelector('#mode').click();true").await;
        wait_for(&web, "!!document.querySelector('[data-do=settings]')").await;
        evaluate(
            &web,
            "document.querySelector('[data-do=settings]').click();true",
        )
        .await;
        let dialog = wait_widget(|| {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.title().as_deref() == Some("Settings"))
        })
        .await;
        assert_eq!(
            evaluate(
                &web,
                "document.querySelectorAll('input[type=password]').length"
            )
            .await,
            "0"
        );
        let fields = dialog.child().unwrap().observe_children();
        let timeout = fields
            .iter::<glib::Object>()
            .flatten()
            .find_map(|w| w.downcast::<gtk::DropDown>().ok())
            .unwrap();
        assert_eq!(crate::vault::LOCK_MINUTES[timeout.selected() as usize], 15);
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
            .child()
            .unwrap()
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
            let reopened = window.child().and_downcast::<WebView>().unwrap();
            wait_for(&reopened, "document.body.innerText.includes('Test Card')").await;
            evaluate(&reopened,"document.querySelector('[data-do=accounts]').click();document.querySelector('[data-do=settings]').click();true").await;
            let overlay = wait_widget(|| {
                gtk::Window::list_toplevels()
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::Window>().ok())
                    .find(|w| w.is_visible() && w.title().as_deref() == Some("Settings"))
            })
            .await;
            let saved = overlay
                .child()
                .unwrap()
                .observe_children()
                .iter::<glib::Object>()
                .flatten()
                .find_map(|w| w.downcast::<gtk::DropDown>().ok())
                .unwrap();
            assert_eq!(crate::vault::LOCK_MINUTES[saved.selected() as usize], 30);
            WidgetExt::activate_action(&window, "win.lock", None).unwrap();
            wait_widget(|| window.child().and_downcast::<gtk::Box>()).await;
            assert!(!overlay.is_visible());
            glib::timeout_future(Duration::from_millis(100)).await;
            unlock(&window, false).await;
            let reopened = window.child().and_downcast::<WebView>().unwrap();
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
    panic!("Expected native widget did not appear");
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
    wait_widget(|| window.child().and_downcast::<WebView>()).await;
}
