use crate::studio::Studio;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    sync::mpsc,
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, HSTRING, PWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
};
type AppResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

thread_local! {static DIRTY:Cell<bool>=const{Cell::new(false)};}
thread_local! {static EXPORTING:Cell<bool>=const{Cell::new(false)};}
pub fn alert(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Fluent Music"), MB_ICONERROR);
    }
}
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_CLOSE if EXPORTING.get() => {
            MessageBoxW(
                Some(hwnd),
                w!("Attends la fin de l’export audio avant de fermer le studio."),
                w!("Fluent Music"),
                MB_OK,
            );
            LRESULT(0)
        }
        WM_CLOSE if DIRTY.get() => {
            if MessageBoxW(
                Some(hwnd),
                w!("Quitter sans enregistrer les modifications ?"),
                w!("Fluent Music"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
            {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp.0 as *mut MINMAXINFO);
            mm.ptMinTrackSize.x = 840;
            mm.ptMinTrackSize.y = 580;
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let rect = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
fn markup(check: bool) -> String {
    include_str!("../ui/index.html")
        .replace("/*RACK_CSS*/", include_str!("../ui/rack.css"))
        .replace("/*MIX_JS*/", include_str!("../ui/mix.js"))
        .replace("/*MIX_CSS*/", include_str!("../ui/mix.css"))
        .replace("/*RACK_JS*/", include_str!("../ui/rack.js"))
        .replace("/*STUDIO_CSS*/", include_str!("../ui/studio.css"))
        .replace("/*EDITOR_CSS*/", include_str!("../ui/editor.css"))
        .replace("/*EDITOR_JS*/", include_str!("../ui/editor.js"))
        .replace(
            "/*CHECK*/",
            if check { "window.checkMode=true;" } else { "" },
        )
        .replace("/*STUDIO_JS*/", include_str!("../ui/studio.js"))
}
pub fn run(check: bool) -> AppResult<String> {
    // The single-threaded apartment owns every window, dialog and WebView2 callback.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = w!("FluentMusicPorcelaine");
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            Default::default(),
            class,
            w!("Fluent Music"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            840,
            None,
            None,
            Some(instance),
            None,
        )?;
        let folder = std::env::var_os("LOCALAPPDATA").ok_or("Dossier d'application absent")?;
        let folder = std::path::PathBuf::from(folder)
            .join("Fluent Music")
            .join(if check { "TestWebView" } else { "WebView" });
        std::fs::create_dir_all(&folder)?;
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                CreateCoreWebView2EnvironmentWithOptions(
                    None,
                    &HSTRING::from(folder.as_os_str()),
                    None,
                    &handler,
                )
                .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |err, env| {
                err?;
                let _ = tx.send(env);
                Ok(())
            }),
        )?;
        let env = rx.recv()?.ok_or("WebView2 non disponible")?;
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                env.CreateCoreWebView2Controller(hwnd, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |err, c| {
                err?;
                let _ = tx.send(c);
                Ok(())
            }),
        )?;
        let controller = rx.recv()?.ok_or("Fenêtre WebView2 indisponible")?;
        let view = controller.CoreWebView2()?;
        if let Ok(c) = controller.cast::<ICoreWebView2Controller4>() {
            c.SetAllowExternalDrop(false)?;
        }
        let settings = view.Settings()?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
            s.SetAreBrowserAcceleratorKeysEnabled(false)?;
        }
        let (tx, rx) = mpsc::channel::<Value>();
        let mut token = 0;
        view.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut ptr = PWSTR::null();
                    a.WebMessageAsJson(&mut ptr)?;
                    let data = CoTaskMemPWSTR::from(ptr).to_string();
                    if let Ok(v) = serde_json::from_str(&data) {
                        let _ = tx.send(v);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let initial = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let nav = initial.clone();
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut ptr = PWSTR::null();
                    a.Uri(&mut ptr)?;
                    let uri = CoTaskMemPWSTR::from(ptr).to_string();
                    if nav.borrow().is_empty()
                        && (uri == "about:blank" || uri.starts_with("data:text/html"))
                    {
                        *nav.borrow_mut() = uri.chars().take(35).collect();
                    } else {
                        if nav.borrow().is_empty() {
                            *nav.borrow_mut() =
                                format!("blocked {}", uri.chars().take(35).collect::<String>());
                        }
                        a.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        if !check {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect)?;
        controller.SetBounds(rect)?;
        controller.SetIsVisible(true)?;
        view.NavigateToString(&HSTRING::from(markup(check)))?;
        let mut app = Studio::new();
        let mut msg = MSG::default();
        if SetTimer(Some(hwnd), 1, 33, None) == 0 {
            return Err("Horloge d’interface indisponible".into());
        }
        let start = Instant::now();
        let mut ready = false;
        let mut report = String::new();
        let publish = |v: Value| {
            if !v.is_null() {
                let _ = view.PostWebMessageAsJson(&HSTRING::from(v.to_string()));
            }
        };
        'events: while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if msg.message == WM_TIMER && msg.hwnd == hwnd {
                let mut bounds = RECT::default();
                if GetClientRect(hwnd, &mut bounds).is_ok() && rect != bounds {
                    rect = bounds;
                    controller.SetBounds(rect)?;
                    let _ = controller.NotifyParentWindowPositionChanged();
                }
                if ready {
                    publish(app.tick());
                    DIRTY.set(app.dirty);
                    EXPORTING.set(app.exporting.is_some());
                }
                if check && start.elapsed() > Duration::from_secs(6) {
                    return Err(format!(
                        "Délai de la vue, adresse {:?}, prête {ready}, audio {}",
                        initial.borrow(),
                        app.tick()
                    )
                    .into());
                }
            }
            // Native file dialogs run outside WebView callbacks to avoid nested event loops.
            while let Ok(v) = rx.try_recv() {
                if v["type"] == "ready" {
                    ready = true;
                    if !check {
                        let prefs = std::path::PathBuf::from(
                            std::env::var_os("LOCALAPPDATA").unwrap_or_default(),
                        )
                        .join("Fluent Music/theme.txt");
                        publish(
                            json!({"type":"theme","light":std::fs::read_to_string(prefs).unwrap_or_default()=="light"}),
                        );
                    }
                    continue;
                }
                if v["type"] == "zoom" {
                    if let Some(zoom) = v["value"].as_f64() {
                        controller.SetZoomFactor(zoom.clamp(0.65, 1.8))?;
                    }
                    continue;
                }
                if v["type"] == "theme" {
                    if !check {
                        let prefs = std::path::PathBuf::from(
                            std::env::var_os("LOCALAPPDATA").unwrap_or_default(),
                        )
                        .join("Fluent Music/theme.txt");
                        let _ = std::fs::write(
                            prefs,
                            if v["light"] == true { "light" } else { "dark" },
                        );
                    }
                    continue;
                }
                if check && v["type"] == "check" {
                    let bridge = crate::bridge_test();
                    let audio = app.tick();
                    report =
                        json!({"ui":v,"audio":audio,"arch":std::env::consts::ARCH,"bridge":bridge})
                            .to_string();
                    if v["ok"] != true
                        || bridge.is_err()
                        || audio["status"] != ""
                        || audio["frames"].as_u64().unwrap_or_default() == 0
                    {
                        return Err(report.into());
                    }
                    break 'events;
                }
                match app.command(hwnd, v) {
                    Ok(result) => publish(result),
                    Err(message) => publish(json!({"type":"error","message":message})),
                }
                DIRTY.set(app.dirty);
                EXPORTING.set(app.exporting.is_some());
            }
        }
        controller.Close()?;
        if check {
            let _ = DestroyWindow(hwnd);
        }
        Ok(report)
    }
}
