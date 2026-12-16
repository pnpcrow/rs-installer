use crate::{engine::Options, package::Bundle};
use anyhow::Result;
use serde_json::Value;
use std::path::PathBuf;

#[cfg(not(windows))]
pub fn studio(_: Option<PathBuf>) -> Result<Value> {
    anyhow::bail!("Studio requires Windows WebView2")
}
#[cfg(not(windows))]
pub fn wizard(_: Bundle, _: Options, _: Option<PathBuf>) -> Result<Value> {
    anyhow::bail!("Wizard requires Windows WebView2")
}
#[cfg(not(windows))]
pub fn notice(msg: &str) {
    eprintln!("{msg}")
}
#[cfg(not(windows))]
pub fn confirm(_: &str) -> bool {
    false
}

#[cfg(windows)]
pub use desktop::*;

#[cfg(windows)]
mod desktop {
    use super::*;
    use crate::{
        engine::{self, Operation},
        model, package,
        project::{self, SourceProject},
    };
    use anyhow::{Context, bail, ensure};
    use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
    use serde_json::json;
    use std::{
        fs,
        io::Write,
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };
    use tao::{
        dpi::LogicalSize,
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
        window::WindowBuilder,
    };
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    pub fn notice(msg: &str) {
        MessageDialog::new()
            .set_title("RS Installer")
            .set_description(msg)
            .show();
    }
    pub fn confirm(msg: &str) -> bool {
        MessageDialog::new()
            .set_title("RS Installer")
            .set_description(msg)
            .set_buttons(MessageButtons::OkCancel)
            .show()
            == MessageDialogResult::Ok
    }
    enum Message {
        Request(Value),
        Response(Value),
        Progress(Value),
    }
    struct Wizard {
        bundle: Bundle,
        options: Options,
        log: Option<PathBuf>,
    }
    pub fn studio(root: Option<PathBuf>) -> Result<Value> {
        // Explorer creates a dedicated console for a console-subsystem executable.
        // Never detach when a caller shares that console.
        if std::env::args_os().len() == 1 {
            use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
            let mut pids = [0; 2];
            // SAFETY: pids holds exactly two writable DWORDs.
            unsafe {
                if GetConsoleProcessList(pids.as_mut_ptr(), 2) == 1 {
                    FreeConsole();
                }
            }
        }
        let root = match root {
            Some(path) => path,
            None if Path::new(project::MANIFEST).is_file() => PathBuf::from("."),
            None => {
                let dir = model::data_home()?.join("RSInstaller/Projects/MyApp");
                if !dir.join(project::MANIFEST).is_file() {
                    project::init(&dir, "my-app", "My App", "ko")?;
                }
                dir
            }
        };
        launch(std::path::absolute(root)?, None)
    }
    pub fn wizard(bundle: Bundle, options: Options, log: Option<PathBuf>) -> Result<Value> {
        launch(
            PathBuf::new(),
            Some(Wizard {
                bundle,
                options,
                log,
            }),
        )
    }
    fn init(root: &Path, w: Option<&Wizard>) -> Result<Value> {
        if let Some(w) = w {
            let mut p = w.bundle.source.project.clone();
            if let Some(lang) = &w.options.language {
                p.wizard_language.clone_from(lang);
            }
            if let Some(ids) = &w.options.modules {
                p.resolve(Some(ids))?;
                for m in &mut p.modules {
                    m.selected = ids.contains(&m.id);
                }
            }
            let signature = &w.bundle.signature;
            let dir = w.options.dir.clone().unwrap_or(p.directory()?);
            return Ok(
                json!({"type":"init","mode":"wizard","directory":dir,"project":p,
                "trusted":signature["trusted"],"certificate":signature["certificate_sha256"]}),
            );
        }
        let src = SourceProject::load(root)?;
        Ok(
            json!({"type":"init","mode":"studio","root":root,"directory":src.project.directory().unwrap_or_default(),
            "project":src.project,"script":src.script}),
        )
    }
    fn response(action: &str, res: Result<Value>) -> Value {
        match res {
            Ok(data) => {
                let message = match action {
                    "save" => "프로젝트를 저장했습니다.".into(),
                    "build" => format!(
                        "서명된 설치 파일을 만들었습니다. {} · {}",
                        data["output"].as_str().unwrap_or(""),
                        if data["signature"]["trusted"] == true {
                            "신뢰된 서명"
                        } else {
                            "개발용 자체 서명"
                        }
                    ),
                    "validate" => "프로젝트와 스크립트 검증을 통과했습니다.".into(),
                    _ => String::new(),
                };
                json!({"type":"result","action":action,"ok":true,"message":message,"data":data})
            }
            Err(e) => {
                json!({"type":"result","action":action,"ok":false,"message":format!("{e:#}")})
            }
        }
    }

    fn dialog(action: &str, msg: &Value, root: &mut PathBuf, studio: bool) -> Result<Value> {
        let picker = FileDialog::new().set_directory(&*root);
        let path = match action {
            "open" if studio => picker.add_filter("installer.json", &["json"]).pick_file(),
            "pick" if studio && msg["folder"] != true => picker.pick_file(),
            "new" | "pick" if studio => picker.pick_folder(),
            "browse" => FileDialog::new().pick_folder(),
            _ => bail!("unsupported action"),
        };
        let Some(path) = path else {
            return Ok(response(action, Ok(Value::Null)));
        };
        match action {
            "new" | "open" => {
                let folder = if action == "new" {
                    project::init(&path, "my-app", "My App", "ko")?;
                    path
                } else {
                    ensure!(
                        path.file_name()
                            .is_some_and(|s| s.eq_ignore_ascii_case(project::MANIFEST)),
                        "installer.json을 선택하세요."
                    );
                    path.parent().context("missing parent")?.to_path_buf()
                };
                let data = init(&folder, None)?;
                *root = folder;
                Ok(data)
            }
            "pick" => {
                let rel = path
                    .strip_prefix(&*root)
                    .context("프로젝트 폴더 내부의 파일을 선택하세요.")?;
                Ok(response(
                    action,
                    Ok(json!(rel.to_string_lossy().replace('\\', "/"))),
                ))
            }
            _ => Ok(response(action, Ok(json!(path)))),
        }
    }

    fn author(root: &Path, action: &str, msg: Value) -> Result<Value> {
        let src: SourceProject = serde_json::from_value(msg)?;
        match action {
            "save" => src.save(root)?,
            "validate" => src.validate(Some(root))?,
            "build" => {
                src.validate(Some(root))?;
                src.save(root)?;
                return package::build(root, &src, |_| Ok(()));
            }
            _ => bail!("unknown command"),
        }
        Ok(Value::Null)
    }
    fn install(
        exe: PathBuf,
        mut options: Options,
        log: Option<PathBuf>,
        msg: Value,
        cancel: &AtomicBool,
        send: &EventLoopProxy<Message>,
    ) -> Result<Value> {
        let bundle = Bundle::open(&exe)?;
        let dir = PathBuf::from(
            msg["directory"]
                .as_str()
                .context("invalid install directory")?,
        );
        ensure!(dir.is_absolute(), "절대 경로를 입력하세요.");
        options.dir = Some(dir);
        options.modules = Some(serde_json::from_value(msg["modules"].clone())?);
        options.allow_build = msg["allowBuild"] == true;
        options.accept_license = msg["acceptLicense"] == true;
        let mut file = log
            .map(|path| fs::File::options().create(true).append(true).open(path))
            .transpose()?;
        let result = engine::run(
            bundle,
            Operation::Install,
            options,
            &mut |percent, status| {
                ensure!(!cancel.load(Ordering::Relaxed), "설치를 취소했습니다.");
                let event = json!({"type":"progress","percent":percent,"message":status});
                if let Some(f) = &mut file {
                    writeln!(f, "{event}")?;
                }
                let _ = send.send_event(Message::Progress(event));
                Ok(())
            },
        );
        if let Some(f) = &mut file {
            let _ = writeln!(
                f,
                "{}",
                match &result {
                    Ok(data) => data.clone(),
                    Err(e) => json!({"error":format!("{e:#}")}),
                }
            );
        }
        result
    }
    fn launch(mut root: PathBuf, wizard: Option<Wizard>) -> Result<Value> {
        let initial = init(&root, wizard.as_ref())?;
        let studio = wizard.is_none();
        let events = EventLoopBuilder::<Message>::with_user_event().build();
        let title = if let Some(w) = &wizard {
            let p = &w.bundle.source.project;
            if w.options.language.as_ref().unwrap_or(&p.wizard_language) == "en" {
                format!("{} Setup", p.app.name)
            } else {
                format!("{} 설치", p.app.name)
            }
        } else {
            "RS Installer Studio".to_owned()
        };
        let window = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(if studio {
                LogicalSize::new(1376., 860.)
            } else {
                LogicalSize::new(820., 540.)
            })
            .with_min_inner_size(if studio {
                LogicalSize::new(1024., 650.)
            } else {
                LogicalSize::new(680., 470.)
            })
            .build(&events)?;
        let html = include_str!("../ui/index.html")
            .replace("<!--STYLE-->", include_str!("../ui/studio.css"))
            .replace("/*SCRIPT*/", include_str!("../ui/studio.js"));
        let sender = events.create_proxy();
        let mut context = WebContext::new(Some(model::data_home()?.join("RSInstaller/WebView")));
        // NavigateToString may report a data URL instead of about:blank.
        // Accept the initial embedded document only. Reject every later navigation.
        let first_navigation = std::cell::Cell::new(true);
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_html(html)
            .with_devtools(false)
            .with_navigation_handler(move |_| first_navigation.replace(false))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |request| {
                if let Ok(data) = serde_json::from_str(request.body()) {
                    let _ = sender.send_event(Message::Request(data));
                }
            })
            .build(&window)
            .context("Microsoft Edge WebView2 Runtime이 필요합니다.")?;
        let worker = events.create_proxy();
        let mut busy = false;
        let mut started = false;
        let cancel = Arc::new(AtomicBool::new(false));
        events.run(move |event, _, flow| {
            *flow = ControlFlow::Wait;
            let _keep_alive = (&window, &context);
            let reply = |data: &Value| {
                if let Err(e) = view.evaluate_script(&format!("window.receive({data})")) {
                    eprintln!("IPC: {e}");
                }
            };
            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    ..
                } => {
                    if started {
                        reply(&json!({"type":"close"}));
                    } else {
                        *flow = ControlFlow::Exit;
                    }
                }
                Event::UserEvent(Message::Progress(data)) => reply(&data),
                Event::UserEvent(Message::Response(data)) => {
                    busy = false;
                    reply(&data);
                }
                Event::UserEvent(Message::Request(msg)) => {
                    let action = msg["action"].as_str().unwrap_or_default().to_owned();
                    match action.as_str() {
                        "ready" if !started => {
                            started = true;
                            reply(&initial);
                        }
                        "quit" if !busy => *flow = ControlFlow::Exit,
                        "cancel" => cancel.store(true, Ordering::Relaxed),
                        _ if busy => {}
                        "open" | "new" | "pick" | "browse" => {
                            match dialog(&action, &msg, &mut root, studio) {
                                Ok(data) => reply(&data),
                                Err(e) => reply(&response(&action, Err(e))),
                            }
                        }
                        "save" | "validate" | "build" if studio => {
                            busy = true;
                            let send = worker.clone();
                            let dir = root.clone();
                            thread::spawn(move || {
                                let res = author(&dir, &action, msg);
                                let _ = send.send_event(Message::Response(response(&action, res)));
                            });
                        }
                        "install" if !studio => {
                            busy = true;
                            cancel.store(false, Ordering::Relaxed);
                            let stop = cancel.clone();
                            let send = worker.clone();
                            let w = wizard.as_ref().unwrap();
                            let (exe, options, log) =
                                (w.bundle.exe.clone(), w.options.clone(), w.log.clone());
                            thread::spawn(move || {
                                let res = install(exe, options, log, msg, &stop, &send);
                                let _ = send.send_event(Message::Response(response(&action, res)));
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        })
    }
}
