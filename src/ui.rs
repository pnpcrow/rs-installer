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
#[cfg(not(windows))]
pub fn choose_msi(
    _: &crate::model::Project,
    _: &crate::engine::Detection,
    _: &Options,
) -> Result<Options> {
    anyhow::bail!("Windows Installer is required")
}

#[cfg(windows)]
pub use desktop::*;

#[cfg(windows)]
mod desktop {
    use super::*;
    use crate::{
        assets,
        engine::{self, Operation},
        eula, icons, localization, model, native_msi, package,
        project::{self, SourceProject},
    };
    use anyhow::{Context, bail, ensure};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
    use serde_json::json;
    use std::{
        fs,
        io::{Read, Write},
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };
    use tao::{
        dpi::{LogicalSize, PhysicalSize},
        event::{Event, WindowEvent},
        event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
        platform::{
            run_return::EventLoopExtRunReturn,
            windows::{IconExtWindows, WindowBuilderExtWindows},
        },
        window::{Icon, ResizeDirection, WindowBuilder},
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
    pub fn choose_msi(
        p: &model::Project,
        d: &engine::Detection,
        opts: &Options,
    ) -> Result<Options> {
        let mut chosen = opts.clone();
        let en = p.wizard_language == "en";
        let Some(version) = d.installed_version.as_deref() else {
            return Ok(chosen);
        };
        let title = format!("{} · {version}", p.app.name);
        if d.action == Operation::Repair && opts.mode.is_none() {
            let (repair, reinstall, cancel, description) = if en {
                (
                    "Repair",
                    "Reinstall",
                    "Cancel",
                    "This version is installed.\n\nYes · Repair restores missing files and settings.\nNo · Reinstall replaces program files and keeps settings.",
                )
            } else {
                (
                    "리페어",
                    "재설치",
                    "취소",
                    "같은 버전이 설치되어 있습니다.\n\n예 · 리페어로 누락된 파일과 설정만 복구합니다.\n아니요 · 재설치로 설정을 유지하고 프로그램 파일을 다시 설치합니다.",
                )
            };
            let answer = MessageDialog::new()
                .set_title(&title)
                .set_description(description)
                .set_buttons(MessageButtons::YesNoCancelCustom(
                    repair.into(),
                    reinstall.into(),
                    cancel.into(),
                ))
                .show();
            chosen.mode = Some(match answer {
                MessageDialogResult::Yes => Operation::Repair,
                MessageDialogResult::No => Operation::Reinstall,
                MessageDialogResult::Custom(label) if label == repair => Operation::Repair,
                MessageDialogResult::Custom(label) if label == reinstall => Operation::Reinstall,
                _ => bail!("cancelled"),
            });
        } else if d.action == Operation::Rollback
            && opts.mode.is_none_or(|v| v == Operation::Rollback)
        {
            let warning = d.warning.as_deref().context("missing rollback warning")?;
            let question = if en {
                "Roll back to this version?"
            } else {
                "이 버전으로 롤백하시겠습니까?"
            };
            let answer = MessageDialog::new()
                .set_title("RS Installer")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!(
                    "{title} → {}\n{}\n\n{warning}\n\n{question}",
                    p.app.version,
                    engine::directory(p, opts.dir.as_deref())?.display()
                ))
                .set_buttons(MessageButtons::YesNoCancel)
                .show();
            ensure!(answer == MessageDialogResult::Yes, "cancelled");
            chosen.mode = Some(Operation::Rollback);
            chosen.accept_rollback = true;
        }
        Ok(chosen)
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
        // Keep the confirmed installation independently of web view state,
        // including for unregistered apps found by choosing a custom folder.
        installed_dir: Option<PathBuf>,
    }
    impl Wizard {
        fn project(&self) -> &model::Project {
            self.bundle
                .msi
                .as_ref()
                .filter(|db| !db.managed)
                .map_or(&self.bundle.source.project, |db| &db.project)
        }

        fn can_browse(&self) -> bool {
            self.installed_dir.is_none() && self.project().scope == model::Scope::User
        }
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
                installed_dir: None,
            }),
        )
    }
    const STUDIO_THEME_PATH: &str = "RSInstaller/studio-theme.txt";

    // This preference belongs to the Studio shell, never to the authored installer.
    fn studio_theme(home: &Path) -> &'static str {
        let mut stored = String::new();
        let read = fs::File::open(home.join(STUDIO_THEME_PATH))
            .and_then(|file| file.take(16).read_to_string(&mut stored));
        match read {
            Ok(_) if stored.trim() == "mint" => "mint",
            _ => "ferris",
        }
    }

    fn save_studio_theme(home: &Path, theme: &Value) -> Result<()> {
        let Some(name @ ("mint" | "ferris")) = theme.as_str() else {
            bail!("지원하지 않는 스튜디오 테마입니다.");
        };
        project::atomic(&home.join(STUDIO_THEME_PATH), name.as_bytes())
            .context("스튜디오 테마를 저장할 수 없습니다.")
    }

    fn studio_previews(root: &Path, project: &model::Project) -> Value {
        // Let Studio open projects with moved assets so they can be repaired.
        // Validation and builds still require all referenced files.
        let icon = icons::resolve(root, project)
            .and_then(|i| icons::preview(&i.bytes))
            .ok();
        let image = if project.theme.background_image.is_empty() {
            None
        } else {
            let mut p = project.clone();
            p.theme.backdrop = "image".into();
            assets::background(root, &p).ok().flatten()
        };
        json!({"icon_preview":icon.as_deref().map(assets::data_url),
               "background_preview":image.as_deref().map(assets::data_url)})
    }

    fn init(root: &Path, w: Option<&mut Wizard>) -> Result<Value> {
        if let Some(w) = w {
            let mut p = w.bundle.source.project.clone();
            let background = w.bundle.artwork(assets::BACKGROUND)?;
            let icon = w.bundle.artwork(assets::ICON)?;
            ensure!(
                p.theme.backdrop != "image" || background.is_some(),
                "Missing installer background"
            );
            if let Some(ids) = &w.options.modules {
                p.resolve(Some(ids))?;
                for m in &mut p.modules {
                    m.selected = ids.contains(&m.id);
                }
            }
            let signature = &w.bundle.signature;
            let dir = engine::directory(w.project(), w.options.dir.as_deref())?;
            let detection = if let Some(db) = w.bundle.msi.as_ref().filter(|db| !db.managed) {
                native_msi::detect(&db.project)?
            } else {
                engine::detect_exe(&p, &dir, signature["certificate_sha256"].as_str())?
            };
            let language = engine::language(w.project(), &w.options, &detection)?;
            w.options.migration_preview = detection.migration.clone();
            if detection.installed_version.is_some() {
                w.installed_dir = Some(dir.clone());
            }
            return Ok(
                json!({"type":"init","mode":"wizard","directory":dir,"project":p,
                "language":language,"language_explicit":w.options.language.is_some(),
                "background_preview":background,"icon_preview":icon,
                "detection":detection,"requested_mode":w.options.mode,"requested_modules":w.options.modules,
                "trusted":signature["trusted"],"certificate":signature["certificate_sha256"]}),
            );
        }
        let src = SourceProject::load(root)?;
        let previews = studio_previews(root, &src.project);
        Ok(
            json!({"type":"init","mode":"studio","root":root,"directory":src.project.directory().unwrap_or_default(),
            "eula_templates":{"ko":eula::template("ko"),"en":eula::template("en")},
            "language_templates":{"ko":project::language_template("ko")?,"en":project::language_template("en")?},
            "display_language":localization::display_language(),
            "icon_preview":previews["icon_preview"], "background_preview":previews["background_preview"],
            "studio_theme":studio_theme(&model::data_home()?),"project":src.project,"script":src.script}),
        )
    }
    fn response(action: &str, res: Result<Value>) -> Value {
        match res {
            Ok(data) => {
                let message = match action {
                    "save" => "프로젝트를 저장했습니다.".into(),
                    "build" if data["exe"].is_object() && data["msi"].is_object() => {
                        "서명된 EXE와 MSI를 만들었습니다.".into()
                    }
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
            "import-language" if studio => {
                picker.add_filter("번역 파일 (JSON)", &["json"]).pick_file()
            }
            "export-language" if studio => {
                let tag = msg["translation"]["language"]
                    .as_str()
                    .context("missing language")?;
                ensure!(localization::valid_tag(tag), "invalid language tag");
                picker
                    .add_filter("번역 파일 (JSON)", &["json"])
                    .set_file_name(format!("translation.{tag}.json"))
                    .save_file()
            }
            "import-eula" if studio => picker
                .add_filter("사용권 계약 (UTF-8 텍스트)", &["txt", "md"])
                .pick_file(),
            "import-tls" if studio => picker
                .add_filter(
                    "HTTPS 공개 인증서 (PEM, DER)",
                    &["pem", "der", "crt", "cer"],
                )
                .pick_file(),
            "pick-asset" if studio => match msg["kind"].as_str() {
                Some("icon") => picker.add_filter("앱 아이콘", &["ico", "png"]).pick_file(),
                Some("background") => picker
                    .add_filter("배경 이미지", &["png", "jpg", "jpeg", "webp"])
                    .pick_file(),
                _ => bail!("Unknown asset type"),
            },
            "pick" if studio && msg["folder"] != true => picker.pick_file(),
            "new" | "pick" if studio => picker.pick_folder(),
            "browse" => FileDialog::new().pick_folder(),
            _ => bail!("unsupported action"),
        };
        let Some(path) = path else {
            return Ok(response(action, Ok(Value::Null)));
        };
        match action {
            "import-language" => Ok(response(action, Ok(localization::read_file(&path)?))),
            "export-language" => {
                localization::write_file(&path, msg["translation"].clone())?;
                Ok(response(action, Ok(json!(path))))
            }
            "import-eula" => Ok(response(action, Ok(json!(eula::read_text(&path)?)))),
            "import-tls" => {
                let mode = serde_json::from_value(msg["mode"].clone())?;
                Ok(response(
                    action,
                    Ok(json!(crate::tls::import(&path, mode)?)),
                ))
            }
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
            "pick-asset" => {
                let kind = msg["kind"].as_str().context("Missing asset type")?;
                let (path, preview) = assets::import(root, &path, kind)?;
                Ok(response(
                    action,
                    Ok(json!({"kind":kind,"path":path,"preview":preview})),
                ))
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
        let both = msg["both"] == true;
        let mut src: SourceProject = serde_json::from_value(msg)?;
        eula::normalize(&mut src.project);
        match action {
            "save" => src.save(root)?,
            "validate" => src.validate(Some(root))?,
            "build" => {
                src.validate(Some(root))?;
                src.save(root)?;
                return package::build(root, &src, both, |_| Ok(()));
            }
            _ => bail!("unknown command"),
        }
        Ok(Value::Null)
    }
    fn requested_directory(msg: &Value) -> Result<&Path> {
        let dir = Path::new(
            msg["directory"]
                .as_str()
                .context("invalid install directory")?,
        );
        ensure!(dir.is_absolute(), "절대 경로를 입력하세요.");
        Ok(dir)
    }

    fn detect(w: &mut Wizard, msg: &Value, confirm: bool) -> Result<Value> {
        ensure!(w.can_browse(), "설치 경로가 고정되어 있습니다.");
        let requested = requested_directory(msg)?;
        let dir = engine::directory(w.project(), Some(requested))?;
        let found = if let Some(db) = w.bundle.msi.as_ref().filter(|db| !db.managed) {
            native_msi::detect(&db.project)?
        } else {
            engine::detect_exe(
                &w.bundle.source.project,
                &dir,
                w.bundle.signature["certificate_sha256"].as_str(),
            )?
        };
        let mut detected = json!(found);
        detected["language"] = json!(engine::language(w.project(), &w.options, &found)?);
        if confirm {
            // Keystrokes only probe. Recheck on Next before accepting a
            // maintenance operation and locking the folder for this session.
            ensure!(
                found.installed_version.is_some(),
                "기존 설치 상태가 변경되었습니다. Check the installation folder again."
            );
            detected["directory"] = json!(dir);
            w.installed_dir = Some(dir);
            w.options.migration_preview = found.migration;
        } else {
            detected["directory"] = json!(requested);
        }
        Ok(detected)
    }

    fn install_options(w: &Wizard, msg: &Value) -> Result<Options> {
        let mut options = w.options.clone();
        if let Some(value) = msg.get("language") {
            let tag = value.as_str().context("invalid language")?;
            let lang = localization::resolve(w.project(), Some(tag), None)?;
            if options.language.is_some() {
                ensure!(
                    localization::resolve(w.project(), options.language.as_deref(), None)? == lang,
                    "language was specified on the command line"
                );
            }
            options.language = Some(lang);
        } else {
            ensure!(
                w.project().localization.translations.is_empty(),
                "missing installer language"
            );
        }
        let dir = requested_directory(msg)?;
        let mode: Operation = serde_json::from_value(msg["mode"].clone())?;
        ensure!(mode != Operation::Uninstall, "invalid install mode");
        options.dir = Some(match &w.installed_dir {
            Some(fixed) => {
                ensure!(
                    mode != Operation::Install,
                    "기존 설치를 유지 관리할 작업을 선택하세요."
                );
                engine::fixed_directory(fixed, Some(dir))?
            }
            None => {
                ensure!(mode == Operation::Install, "먼저 기존 설치를 확인하세요.");
                dir.to_owned()
            }
        });
        options.mode = Some(mode);
        options.accept_migration = msg["accept_migration"] == true;
        ensure!(
            options.accept_migration == (mode == Operation::Migrate)
                && (mode == Operation::Migrate) == options.migration_preview.is_some(),
            "이전 설치를 확인하고 마이그레이션에 동의하세요."
        );
        options.accept_rollback = msg["accept_rollback"] == true;
        options.modules = Some(serde_json::from_value(msg["modules"].clone())?);
        options.allow_build = msg["allowBuild"] == true;
        options.accept_license = msg["acceptLicense"] == true;
        options.defer_desktop = true;
        Ok(options)
    }

    fn install(
        exe: PathBuf,
        msi: Option<Arc<native_msi::Verified>>,
        options: Options,
        log: Option<PathBuf>,
        cancel: &AtomicBool,
        send: &EventLoopProxy<Message>,
    ) -> Result<Value> {
        let mut bundle = Bundle::open(&exe)?;
        bundle.msi = msi;
        let cancelled = localization::text(
            &bundle.source.project,
            options
                .language
                .as_ref()
                .unwrap_or(&bundle.source.project.wizard_language),
            "cancelled",
        )
        .to_owned();
        let mut file = log
            .map(|path| fs::File::options().create(true).append(true).open(path))
            .transpose()?;
        let result = native_msi::run(
            bundle,
            Operation::Install,
            options,
            &mut |percent, status| {
                ensure!(!cancel.load(Ordering::Relaxed), "{cancelled}");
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
    const FERRIS_WEBP: &[u8] = include_bytes!("../ui/assets/ferris.webp");
    const IMAGE_SLOT: &str = "/*FERRIS_WEBP*/";
    const PRESETS_SLOT: &str = "/*THEME_PRESETS*/[]";

    fn webview_html() -> Result<String> {
        let script = include_str!("../ui/studio.js")
            .replacen("/*WIZARD_TEXT*/{}", localization::WIZARD_TEXT, 1)
            .replacen("/*STUDIO_MARK*/", include_str!("../artwork/studio.svg"), 1)
            .replacen(PRESETS_SLOT, project::THEMES, 1)
            .replacen(IMAGE_SLOT, &STANDARD.encode(FERRIS_WEBP), 1);
        let html = include_str!("../ui/index.html")
            .replace("<!--STYLE-->", include_str!("../ui/studio.css"))
            .replace("/*SCRIPT*/", &script);
        // WebView2 NavigateToString limits the complete inline document to 2 MB.
        // Check both the UTF-8 source and the UTF-16 string passed to Windows.
        const LIMIT: usize = 2_000_000;
        ensure!(
            html.len() < LIMIT && html.encode_utf16().count() * size_of::<u16>() < LIMIT,
            "Embedded HTML exceeds the WebView2 NavigateToString limit"
        );
        Ok(html)
    }

    /// Windows accepts direct system commands even when the size and maximize
    /// controls are disabled. Filter them on the fixed wizard's HWND only.
    fn lock_frame(window: &tao::window::Window) -> Result<()> {
        use tao::platform::windows::WindowExtWindows;
        use windows::Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SC_MAXIMIZE, SC_SIZE, WM_NCDESTROY, WM_SYSCOMMAND,
        };

        unsafe extern "system" fn filter(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
            id: usize,
            _: usize,
        ) -> LRESULT {
            // Windows reserves the low four bits of WM_SYSCOMMAND.
            if msg == WM_SYSCOMMAND && matches!(wp.0 as u32 & 0xfff0, SC_SIZE | SC_MAXIMIZE) {
                return LRESULT(0);
            }
            // SAFETY: the OS supplied this live HWND and callback ID. Forward
            // every other message unchanged to the rest of the window chain.
            unsafe {
                if msg == WM_NCDESTROY {
                    let _ = RemoveWindowSubclass(hwnd, Some(filter), id);
                }
                DefSubclassProc(hwnd, msg, wp, lp)
            }
        }
        // SAFETY: called on the owning thread with no borrowed callback data.
        unsafe { SetWindowSubclass(HWND(window.hwnd() as _), Some(filter), 1, 0) }
            .ok()
            .context("Cannot lock installer window size")
    }

    fn launch(mut root: PathBuf, mut wizard: Option<Wizard>) -> Result<Value> {
        let mut initial = init(&root, wizard.as_mut())?;
        let studio = wizard.is_none();
        let theme = wizard.as_ref().map(|w| &w.bundle.source.project.theme);
        let chromeless = theme.is_some_and(|t| t.chromeless);
        let resizable = theme.is_none_or(|t| t.resizable);
        let html = webview_html()?;
        let home = model::data_home()?;
        let mut events = EventLoopBuilder::<Message>::with_user_event().build();
        let title = if let Some(w) = &wizard {
            let p = &w.bundle.source.project;
            let tag = initial["language"].as_str().unwrap_or(&p.wizard_language);
            format!(
                "{} {}",
                p.app.name,
                localization::text(p, tag, "windowTitle")
            )
        } else {
            "RS Installer Studio".to_owned()
        };
        let size = if studio {
            LogicalSize::new(1376., 860.)
        } else {
            LogicalSize::new(820., 540.)
        };
        let builder = WindowBuilder::new()
            .with_title(title)
            .with_decorations(!chromeless)
            .with_resizable(resizable)
            .with_maximizable(resizable)
            .with_window_icon(Icon::from_resource(1, Some(PhysicalSize::new(32, 32))).ok())
            .with_taskbar_icon(Icon::from_resource(1, Some(PhysicalSize::new(64, 64))).ok())
            .with_inner_size(size);
        let builder = if resizable {
            builder.with_min_inner_size(if studio {
                LogicalSize::new(1024., 650.)
            } else {
                LogicalSize::new(680., 470.)
            })
        } else {
            // Constrain the client area in logical units so DPI changes still work.
            builder.with_min_inner_size(size).with_max_inner_size(size)
        };
        let window = builder.build(&events)?;
        if !resizable {
            lock_frame(&window)?;
        }
        let sender = events.create_proxy();
        let mut context = WebContext::new(Some(home.join("RSInstaller/WebView")));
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
        let mut completed: Option<Value> = None;
        let mut started = false;
        let mut maximized = false;
        let cancel = Arc::new(AtomicBool::new(false));
        events.run_return(move |event, _, flow| {
            *flow = ControlFlow::Wait;
            let _keep_alive = (&window, &context);
            let reply = |data: &Value| {
                if let Err(e) = view.evaluate_script(&format!("window.receive({data})")) {
                    eprintln!("IPC: {e}");
                }
            };
            match event {
                Event::WindowEvent {
                    event: WindowEvent::Resized(_),
                    ..
                } if started && chromeless && resizable && !window.is_minimized() => {
                    // Windows can also maximize/restore the wizard via the system menu.
                    let current = window.is_maximized();
                    if current != maximized {
                        maximized = current;
                        reply(&json!({"type":"window-state","maximized":maximized}));
                    }
                }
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
                    if data["action"] == "install"
                        && data["ok"] == true
                        && (data["data"]["desktop_shortcut"].is_object()
                            || data["data"]["startup"].is_object()
                            || data["data"]["restart_app"] == true)
                    {
                        completed = Some(data["data"].clone());
                    } else if data["action"] == "finish" && data["ok"] == true {
                        completed = None;
                    }
                    reply(&data);
                }
                Event::UserEvent(Message::Request(msg)) => {
                    let action = msg["action"].as_str().unwrap_or_default().to_owned();
                    match action.as_str() {
                        "ready" if !started => {
                            started = true;
                            maximized = window.is_maximized();
                            initial["maximized"] = json!(maximized);
                            reply(&initial);
                        }
                        "quit" if !busy => *flow = ControlFlow::Exit,
                        "cancel" => cancel.store(true, Ordering::Relaxed),
                        "window-drag" if chromeless => {
                            let _ = window.drag_window();
                        }
                        "window-resize" if chromeless && resizable && !window.is_maximized() => {
                            let _ = window.drag_resize_window(ResizeDirection::SouthEast);
                        }
                        "window-minimize" if chromeless => window.set_minimized(true),
                        "window-maximize" if chromeless && resizable => {
                            window.set_maximized(!window.is_maximized())
                        }
                        "studio-theme" if studio => {
                            if let Err(e) = save_studio_theme(&home, &msg["theme"]) {
                                reply(&response(&action, Err(e)));
                            }
                        }
                        _ if busy => {}
                        "language" if !studio => {
                            let p = wizard.as_ref().unwrap().project();
                            if let Some(tag) = msg["language"].as_str()
                                && let Ok(lang) = localization::resolve(p, Some(tag), None)
                            {
                                window.set_title(&format!(
                                    "{} {}",
                                    p.app.name,
                                    localization::text(p, &lang, "windowTitle")
                                ));
                            }
                        }
                        "detect" | "lock-directory" if !studio => {
                            let result =
                                detect(wizard.as_mut().unwrap(), &msg, action == "lock-directory");
                            reply(&response(&action, result));
                        }
                        "refresh-assets" if studio => {
                            let res =
                                serde_json::from_value::<model::Project>(msg["project"].clone())
                                    .map(|p| studio_previews(&root, &p))
                                    .map_err(Into::into);
                            let mut value = response(&action, res);
                            value["revision"] = msg["revision"].clone();
                            reply(&value);
                        }
                        "inspect-legacy" if studio => {
                            let send = worker.clone();
                            thread::spawn(move || {
                                let res = serde_json::from_value(msg["strategy"].clone())
                                    .map_err(anyhow::Error::from)
                                    .and_then(|strategy| {
                                        crate::migration::inspect(
                                            msg["key"].as_str().unwrap_or_default(),
                                            strategy,
                                            msg["executable"].as_str().unwrap_or_default(),
                                        )
                                    });
                                let _ = send.send_event(Message::Progress(response(&action, res)));
                            });
                        }
                        "browse" if !wizard.as_ref().is_some_and(Wizard::can_browse) => {}
                        "open" | "new" | "pick" | "pick-asset" | "import-eula" | "import-tls"
                        | "import-language" | "export-language" | "browse" => {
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
                        "finish" if !studio => {
                            let desktop = msg["desktopShortcut"].as_bool();
                            let startup = msg["startup"].as_bool();
                            let restart = msg["restartApp"].as_bool();
                            let Some(result) = completed
                                .as_ref()
                                .filter(|r| {
                                    desktop.is_some() == r["desktop_shortcut"].is_object()
                                        && startup.is_some() == r["startup"].is_object()
                                        && restart.is_some() == (r["restart_app"] == true)
                                })
                                .cloned()
                            else {
                                reply(&response(
                                    &action,
                                    Err(anyhow::anyhow!("Invalid or expired Finish options")),
                                ));
                                return;
                            };
                            let w = wizard.as_ref().unwrap();
                            let db = w.bundle.msi.clone();
                            let args = w.project().autoupdate.args.clone();
                            let restart = restart.unwrap_or(false);
                            let send = worker.clone();
                            busy = true;
                            thread::spawn(move || {
                                let res = if let Some(db) = db.filter(|db| !db.managed) {
                                    native_msi::finish_wizard(&db, &result, desktop, restart)
                                } else {
                                    engine::finish_wizard(
                                        &result,
                                        desktop,
                                        startup,
                                        restart.then_some(&args),
                                    )
                                };
                                let _ = send.send_event(Message::Response(response(
                                    &action,
                                    res.map(|_| Value::Null),
                                )));
                            });
                        }
                        "install" if !studio && completed.is_none() => {
                            let w = wizard.as_ref().unwrap();
                            let options = match install_options(w, &msg) {
                                Ok(options) => options,
                                Err(e) => {
                                    reply(&response(&action, Err(e)));
                                    return;
                                }
                            };
                            busy = true;
                            cancel.store(false, Ordering::Relaxed);
                            let stop = cancel.clone();
                            let send = worker.clone();
                            let db = w.bundle.msi.clone();
                            let (exe, log) = (w.bundle.exe.clone(), w.log.clone());
                            thread::spawn(move || {
                                let res = install(exe, db, options, log, &stop, &send);
                                let _ = send.send_event(Message::Response(response(&action, res)));
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        });
        Ok(Value::Null)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn wizard_locks_detected_and_confirmed_installations() -> Result<()> {
            if std::env::var_os("RSI_SIGN_THUMBPRINT").is_some()
                || std::env::var_os("RSI_TIMESTAMP_URL").is_some()
            {
                return Ok(());
            }
            let temp = tempfile::tempdir()?;
            let root = temp.path().join("project");
            let id = format!("RsiDirectory{}", uuid::Uuid::new_v4().simple());
            let mut src = project::init(&root, &id, &id, "ko")?;
            src.project.register_uninstaller = false;
            let pair = package::build(&root, &src, true, |_| Ok(()))?;
            let exe = Path::new(pair["exe"]["output"].as_str().unwrap());
            let fresh = temp.path().join("fresh");
            let installed = temp.path().join("설치 폴더");
            let open = |dir: &Path| -> Result<Wizard> {
                let mut wizard = Wizard {
                    bundle: native_msi::unwrap_exe(Bundle::open(exe)?)?,
                    options: Options {
                        dir: Some(dir.to_owned()),
                        ..Options::default()
                    },
                    log: None,
                    installed_dir: None,
                };
                init(&root, Some(&mut wizard))?;
                Ok(wizard)
            };
            let mut wizard = open(&fresh)?;
            assert!(wizard.can_browse());
            let message =
                |path: &Path, mode: &str| json!({"directory":path, "mode":mode,"modules":["core"]});
            assert!(install_options(&wizard, &message(&installed, "install")).is_ok());
            assert!(install_options(&wizard, &message(&installed, "repair")).is_err());

            // Simulate an unregistered install discovered by selecting its folder.
            fs::create_dir(&installed)?;
            let receipt = installed.join(model::RECEIPT);
            let certificate = wizard.bundle.signature["certificate_sha256"].clone();
            let write = || {
                project::save_json(
                    &receipt,
                    &json!({
                        "project":src.project, "modules":["core"], "files":{},
                        "certificate":certificate, "package":"test"
                    }),
                )
            };
            write()?;
            let probe = json!({"directory":installed});
            assert_eq!(detect(&mut wizard, &probe, false)?["action"], "repair");
            assert!(wizard.can_browse());
            fs::remove_file(&receipt)?;
            assert!(detect(&mut wizard, &probe, true).is_err());
            assert!(wizard.can_browse());
            write()?;
            assert_eq!(
                detect(&mut wizard, &probe, true)?["directory"],
                json!(installed)
            );
            for mut fixed in [wizard, open(&installed)?] {
                assert!(!fixed.can_browse());
                assert!(detect(&mut fixed, &json!({"directory":fresh}), false).is_err());
                for mode in ["repair", "reinstall", "update", "rollback"] {
                    assert!(install_options(&fixed, &message(&fresh, mode)).is_err());
                    let options = install_options(&fixed, &message(&installed, mode))?;
                    assert_eq!(options.dir.as_ref(), Some(&installed));
                }
                assert!(install_options(&fixed, &message(&installed, "install")).is_err());
            }
            assert!(!fresh.exists());
            Ok(())
        }

        #[test]
        fn studio_theme_is_local_validated_and_persistent() -> Result<()> {
            let temp = tempfile::tempdir()?;
            let home = temp.path();
            assert_eq!(studio_theme(home), "ferris");
            save_studio_theme(home, &json!("mint"))?;
            assert_eq!(studio_theme(home), "mint");
            for invalid in [Value::Null, json!("other"), json!("mint\n")] {
                assert!(save_studio_theme(home, &invalid).is_err());
                assert_eq!(studio_theme(home), "mint");
            }
            save_studio_theme(home, &json!("ferris"))?;
            let path = home.join(STUDIO_THEME_PATH);
            assert_eq!(fs::read_to_string(&path)?, "ferris");
            fs::write(path, [0xff])?;
            assert_eq!(studio_theme(home), "ferris");
            Ok(())
        }

        #[test]
        fn webview_embeds_one_offline_illustration_within_size_limit() -> Result<()> {
            let html = webview_html()?;
            assert!(FERRIS_WEBP.starts_with(b"RIFF") && &FERRIS_WEBP[8..12] == b"WEBP");
            assert!(!html.contains(IMAGE_SLOT));
            assert!(!html.contains(PRESETS_SLOT));
            assert!(!html.contains("/*WIZARD_TEXT*/{}"));
            assert_eq!(html.matches(localization::WIZARD_TEXT).count(), 1);
            assert_eq!(html.matches(project::THEMES).count(), 1);
            assert_eq!(html.matches(&STANDARD.encode(FERRIS_WEBP)).count(), 1);
            Ok(())
        }
    }
}
