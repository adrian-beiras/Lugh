//! Integración con el escritorio de Linux: instalación en el menú de aplicaciones
//! (`--instalar` / `--desinstalar`) y notificaciones. Solo se compila en Linux.
//!
//! El ejecutable se basta a sí mismo: lleva dentro el icono y crea él mismo su
//! `.desktop`, así que no hace falta ningún script ni paquete para instalarlo.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// El logo en PNG de 256 px; lo genera `build.rs` a partir de `src/logo.rs`.
const ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/lugh.png"));

/// Atiende los argumentos de la línea de órdenes. Devuelve el código de salida
/// si había algo que hacer, o `None` si hay que abrir la app normalmente.
pub fn command_line() -> Option<i32> {
    let arg = std::env::args().nth(1)?;
    let result = match arg.as_str() {
        "--instalar" => install(),
        "--desinstalar" => uninstall(),
        "--version" => {
            println!("lugh {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--ayuda" | "--help" | "-h" => {
            println!(
                "Lugh, apoyo al estudio\n\n\
                 lugh                 abre la app\n\
                 lugh --instalar      la instala para tu usuario, con icono en el lanzador\n\
                 lugh --desinstalar   la quita (tus datos se conservan)\n\
                 lugh --version       muestra la versión"
            );
            Ok(())
        }
        other => {
            eprintln!("lugh: opción desconocida: {other} (prueba --ayuda)");
            return Some(2);
        }
    };
    Some(match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("lugh: {e}");
            1
        }
    })
}

struct Paths {
    bin: PathBuf,
    desktop: PathBuf,
    icon: PathBuf,
}

fn paths() -> std::io::Result<Paths> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| std::io::Error::other("falta la variable HOME"))?;
    let data = crate::model::xdg_data_home().unwrap_or_else(|| home.join(".local/share"));
    Ok(Paths {
        bin: home.join(".local/bin/lugh"),
        // El nombre tiene que coincidir con el `app_id` de la ventana: así es
        // como Wayland (barras, lanzadores...) encuentra su icono.
        desktop: data.join("applications/lugh.desktop"),
        icon: data.join("icons/hicolor/256x256/apps/lugh.png"),
    })
}

/// Escribe en un temporal y lo renombra encima: así se puede actualizar aunque
/// la versión instalada esté abierta en ese momento.
fn replace(path: &Path, write: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("nuevo");
    write(&tmp)?;
    std::fs::rename(&tmp, path)
}

fn install() -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let p = paths()?;
    let exe = std::env::current_exe()?;
    replace(&p.bin, |tmp| {
        std::fs::copy(&exe, tmp)?;
        std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o755))
    })?;
    replace(&p.icon, |tmp| std::fs::write(tmp, ICON))?;
    // Ruta absoluta en `Exec`: ~/.local/bin no suele estar en el PATH de Hyprland.
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Lugh\n\
         GenericName=Apoyo al estudio\n\
         Comment=Tareas, mapas mentales, estadísticas de estudio y temporizador\n\
         Exec=\"{}\"\n\
         Icon=lugh\n\
         Terminal=false\n\
         Categories=Education;\n\
         Keywords=estudio;tareas;pomodoro;temporizador;mapas;\n\
         StartupWMClass=lugh\n",
        p.bin.display()
    );
    replace(&p.desktop, |tmp| std::fs::write(tmp, entry))?;
    println!("Lugh instalado en {}", p.bin.display());
    println!("Ya aparece como \"Lugh\" en tu lanzador (wofi, rofi, fuzzel...).");
    if !["pw-play", "paplay", "aplay"].iter().any(|c| in_path(c)) {
        println!("Aviso: sin pw-play, paplay ni aplay el temporizador no suena. En Arch: sudo pacman -S pipewire-audio");
    }
    if !in_path("notify-send") {
        println!("Aviso: sin notify-send no hay notificaciones. En Arch: sudo pacman -S libnotify");
    }
    Ok(())
}

fn uninstall() -> std::io::Result<()> {
    let p = paths()?;
    for f in [&p.bin, &p.desktop, &p.icon] {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    println!("Lugh desinstalado. Tus datos siguen en {}", crate::model::data_path().display());
    Ok(())
}

fn in_path(cmd: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
}

/// Notificación de escritorio con `notify-send` (mako, dunst, swaync...). Con
/// `sticky` se queda en pantalla hasta que se cierre. Si no está, no pasa nada.
pub fn notify(title: &str, body: &str, sticky: bool) {
    let child = Command::new("notify-send")
        .args(["--app-name=Lugh", "--icon=lugh", "--hint=string:desktop-entry:lugh"])
        .arg(if sticky { "--urgency=critical" } else { "--urgency=normal" })
        .args([title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    // Se espera en otro hilo: sin servidor de notificaciones puede tardar, y el
    // aviso sonoro va justo después.
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}
