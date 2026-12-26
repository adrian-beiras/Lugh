# Rugh
aplicación de organización, control y ayuda para estudiantes.

## Windows

Haz doble clic en `Lugh.exe`.

## Linux

```sh
chmod +x Lugh-linux        # solo si el archivo ha perdido el permiso de ejecución
./Lugh-linux               # abrirla sin instalar
./Lugh-linux --instalar    # añadirla al lanzador (wofi, rofi, fuzzel...)
```

Para actualizarla, repite `--instalar` con el ejecutable nuevo. `lugh --desinstalar` la quita y conserva tus datos.

En Arch con Hyprland funciona en Wayland nativo. Para el sonido y las notificaciones del temporizador:

```sh
sudo pacman -S --needed pipewire-audio libnotify
```

Las notificaciones necesitan además un servidor como mako, dunst o swaync.

## Tus datos

Están en `%APPDATA%\Lugh\lugh.json` (Windows) y `~/.local/share/lugh/lugh.json` (Linux). El formato es el mismo: para pasar de un sistema a otro, copia el archivo con Lugh cerrado.

## Compilar

`bash build-windows.sh` genera `Lugh.exe` y `./build-linux.sh` genera `Lugh-linux`. En Arch, para la versión de Linux basta con `sudo pacman -S --needed rust`.

La versión de Linux incluye la fuente Open Sans (licencia Apache 2.0, ver `assets/`).
