#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod library;
mod player;
mod theme;
mod visual;

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui;
use fs2::FileExt;

fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        rfd::MessageDialog::new()
            .set_title("Waven Custom")
            .set_description(message)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--make-default") {
        return register_windows();
    }

    let profile = library::profile_directory().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    let paths = args
        .into_iter()
        .filter(|arg| !arg.to_string_lossy().starts_with("--"))
        .map(PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect::<Vec<_>>();
    let Some((_lock, receiver)) = start_instance(&profile, &paths).map_err(|e| e.to_string())?
    else {
        return Ok(());
    };

    let (state, warning) = library::State::load(&profile);
    let dimensions = state.theme.window_size();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Waven Custom")
        .with_inner_size(dimensions.map(|value| value * state.window_scale))
        .with_min_inner_size([500.0, 205.0])
        .with_drag_and_drop(true);
    if let Some(position) = state.window_position {
        viewport = viewport.with_position(position);
    }
    if state.always_on_top {
        viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnTop);
    }
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/waven-custom.png"))
    {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Waven Custom",
        options,
        Box::new(move |cc| {
            Ok(Box::new(player::Player::new(
                cc, state, profile, warning, paths, receiver,
            )))
        }),
    )
    .map_err(|e| e.to_string())
}

type Instance = (std::fs::File, Receiver<Vec<PathBuf>>);

fn start_instance(profile: &Path, paths: &[PathBuf]) -> std::io::Result<Option<Instance>> {
    use std::fs::OpenOptions;
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(profile.join("player-rust.lock"))?;
    let endpoint = profile.join("player-rust.endpoint");
    if lock.try_lock_exclusive().is_err() {
        for _ in 0..15 {
            if let Ok(info) = std::fs::read_to_string(&endpoint) {
                if let Some((port, key)) = info.trim().split_once(' ') {
                    if let Ok(port) = port.parse::<u16>() {
                        let socket = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
                        if let Ok(mut stream) =
                            TcpStream::connect_timeout(&socket.into(), Duration::from_millis(100))
                        {
                            let data =
                                serde_json::to_vec(&(key, paths)).map_err(std::io::Error::other)?;
                            stream.set_write_timeout(Some(Duration::from_secs(1)))?;
                            stream.write_all(&data)?;
                            stream.write_all(b"\n")?;
                            return Ok(None);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        return Err(std::io::Error::other(
            "Плеер ещё запускается. Попробуйте открыть файл снова.",
        ));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = uuid::Uuid::new_v4().simple().to_string();
    std::fs::write(endpoint, format!("{} {key}", listener.local_addr()?.port()))?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut reader = BufReader::new(std::io::Read::take(stream, 1_000_000));
            let mut payload = String::new();
            if reader.read_line(&mut payload).is_ok() {
                if let Ok((received, files)) =
                    serde_json::from_str::<(String, Vec<PathBuf>)>(&payload)
                {
                    if received == key && sender.send(files).is_err() {
                        break;
                    }
                }
            }
        }
    });
    Ok(Some((lock, receiver)))
}

#[cfg(windows)]
fn register_windows() -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let portable = exe.with_file_name("portable.flag").is_file();
    let name = if portable {
        "WAVEN Custom Portable"
    } else {
        "WAVEN Custom"
    };
    let progid = if portable {
        "WavenCustom.Portable.Audio"
    } else {
        "WavenCustom.Audio"
    };
    let product = if portable {
        "WavenCustomPortable"
    } else {
        "WavenCustom"
    };
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let set = |key: &str, value: &str, data: &str| -> std::io::Result<()> {
        root.create_subkey(key)?.0.set_value(value, &data)
    };
    (|| -> std::io::Result<()> {
        let classes = format!("Software\\Classes\\{progid}");
        let caps = format!("Software\\{product}\\Capabilities");
        set(&classes, "", "Аудиофайл Waven Custom")?;
        set(
            &format!("{classes}\\shell\\open\\command"),
            "",
            &format!("\"{}\" \"%1\"", exe.display()),
        )?;
        set(
            &format!("{classes}\\DefaultIcon"),
            "",
            &format!("\"{}\",0", exe.display()),
        )?;
        set(&caps, "ApplicationName", name)?;
        set(
            &caps,
            "ApplicationDescription",
            "Локальная музыка и плейлисты",
        )?;
        for ext in library::AUDIO {
            let extension = format!(".{ext}");
            set(&format!("{caps}\\FileAssociations"), &extension, progid)?;
            set(
                &format!("Software\\Classes\\{extension}\\OpenWithProgids"),
                progid,
                "",
            )?;
        }
        set("Software\\RegisteredApplications", name, &caps)?;
        std::process::Command::new("explorer.exe")
            .arg("ms-settings:defaultapps")
            .spawn()?;
        Ok(())
    })()
    .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn register_windows() -> Result<(), String> {
    Err("Настройка ассоциаций доступна в Windows.".to_owned())
}
