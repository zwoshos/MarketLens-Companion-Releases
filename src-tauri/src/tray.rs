use crate::{forever, model::Settings, settings, updater};
use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Manager, Wry,
};

#[derive(Default)]
pub struct TrayUiState {
    retail_status: Mutex<Option<MenuItem<Wry>>>,
    forever_status: Mutex<Option<MenuItem<Wry>>>,
    update: Mutex<Option<MenuItem<Wry>>>,
    open: Mutex<Option<MenuItem<Wry>>>,
    quit: Mutex<Option<MenuItem<Wry>>>,
}

fn label(english: bool, de: &'static str, en: &'static str) -> &'static str {
    if english { en } else { de }
}
fn status(product: &str, enabled: bool, installed: bool, error: bool, english: bool) -> String {
    let text = if !enabled { label(english, "Nicht eingerichtet", "Not configured") }
        else if error { label(english, "Update fehlgeschlagen", "Update failed") }
        else if installed { label(english, "Daten installiert", "Data installed") }
        else { label(english, "Noch nicht installiert", "Not installed yet") };
    format!("{product}: {text}")
}

pub fn setup(app: &App, current: &Settings) -> tauri::Result<()> {
    let english = current.language == "en";
    let f = forever::load(app.handle()).unwrap_or_default();
    let retail_status = MenuItem::with_id(app,"retail_status",status("Retail",current.setup_completed,!current.installed.is_empty(),current.last_error.is_some(),english),false,None::<&str>)?;
    let forever_status = MenuItem::with_id(app,"forever_status",status("Forever",f.setup_completed,f.installed_fingerprint.is_some(),f.last_error.is_some(),english),false,None::<&str>)?;
    let update = MenuItem::with_id(app,"update",label(english,"Alle aktualisieren","Update all"),current.setup_completed||f.setup_completed,None::<&str>)?;
    let open = MenuItem::with_id(app,"open",label(english,"MarketLens Companion öffnen","Open MarketLens Companion"),true,None::<&str>)?;
    let quit = MenuItem::with_id(app,"quit",label(english,"Beenden","Exit"),true,None::<&str>)?;
    let separator1 = PredefinedMenuItem::separator(app)?;
    let separator2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app,&[&retail_status,&forever_status,&separator1,&update,&open,&separator2,&quit])?;
    {
        let ui=app.state::<TrayUiState>();
        *ui.retail_status.lock().expect("tray mutex")=Some(retail_status);
        *ui.forever_status.lock().expect("tray mutex")=Some(forever_status);
        *ui.update.lock().expect("tray mutex")=Some(update);
        *ui.open.lock().expect("tray mutex")=Some(open);
        *ui.quit.lock().expect("tray mutex")=Some(quit);
    }
    let mut builder=TrayIconBuilder::with_id("marketlens-main");
    if let Some(icon)=app.default_window_icon(){builder=builder.icon(icon.clone());}
    builder.tooltip("MarketLens Companion").menu(&menu).show_menu_on_left_click(false)
        .on_menu_event(|app,event|match event.id().as_ref(){
            "open"=>show_main_window(app),
            "update"=>{let handle=app.clone();tauri::async_runtime::spawn(async move{
                if settings::load(&handle).is_ok_and(|s|s.setup_completed){let _=updater::run_update(handle.clone()).await;}
                if forever::load(&handle).is_ok_and(|s|s.setup_completed){let _=forever::update_forever(handle).await;}
            });},
            "quit"=>app.exit(0),_=>{}
        })
        .on_tray_icon_event(|tray,event|{if let TrayIconEvent::Click{button:MouseButton::Left,button_state:MouseButtonState::Up,..}=event{show_main_window(tray.app_handle());}})
        .build(app)?;
    Ok(())
}

pub fn sync(app:&AppHandle,current:&Settings){
    let ui=app.state::<TrayUiState>();let english=current.language=="en";
    let f=forever::load(app).unwrap_or_default();
    if let Ok(guard)=ui.retail_status.lock(){if let Some(item)=guard.as_ref(){let _=item.set_text(status("Retail",current.setup_completed,!current.installed.is_empty(),current.last_error.is_some(),english));}}
    if let Ok(guard)=ui.forever_status.lock(){if let Some(item)=guard.as_ref(){let _=item.set_text(status("Forever",f.setup_completed,f.installed_fingerprint.is_some(),f.last_error.is_some(),english));}}
    if let Ok(guard)=ui.update.lock(){if let Some(item)=guard.as_ref(){let _=item.set_text(label(english,"Alle aktualisieren","Update all"));let _=item.set_enabled(current.setup_completed||f.setup_completed);}}
    if let Ok(guard)=ui.open.lock(){if let Some(item)=guard.as_ref(){let _=item.set_text(label(english,"MarketLens Companion öffnen","Open MarketLens Companion"));}}
    if let Ok(guard) = ui.quit.lock() {
        if let Some(item) = guard.as_ref() {
            let _ = item.set_text(label(english, "Beenden", "Exit"));
        }
    };
}

pub fn show_main_window(app:&AppHandle){if let Some(window)=app.get_webview_window("main"){let _=window.show();let _=window.unminimize();let _=window.set_focus();}}
