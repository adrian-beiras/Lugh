# Lugh

Aplicación de escritorio para organizar y apoyar el estudio, para Windows y Linux.

- **Tareas** con asignatura y fecha de entrega.
- **Mapas mentales** con notas sueltas.
- **Estadísticas** de tus sesiones de estudio.
- **Temporizador**, cronómetro y pomodoro.
- **Sincronización** entre dispositivos con tu cuenta de GitHub (opcional).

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

## Conectar tu cuenta de GitHub

Sirve para tener los mismos datos en varios dispositivos. Lugh los guarda en un repositorio privado de tu cuenta.

### En el primer dispositivo

1. Abre Lugh y pulsa **Conectar cuenta**, abajo a la izquierda.
2. Pulsa **Crear en GitHub** y crea el repositorio. Tiene que llamarse `lugh-datos` y ser **privado**.
3. Pulsa **Crear token** y, en la página de GitHub:
   - En *Repository access*, elige *Only select repositories* y marca `lugh-datos`.
   - En *Permissions*, comprueba que *Contents* está en *Read and write*.
   - Elige cuándo caduca, genera el token y cópialo. GitHub solo lo enseña una vez.
4. Pega el token en Lugh y pulsa **Conectar**.

### En los demás dispositivos

Pulsa **Conectar cuenta** y pega un token: el mismo u otro nuevo creado igual. No hay que volver a crear el repositorio.

### Cómo funciona

- Se comparten las tareas, los mapas, las sesiones de estudio y los tiempos guardados.
- Tus cambios se suben a los pocos segundos. Los de otros dispositivos llegan en un minuto como mucho.
- Sin conexión, Lugh funciona igual y se pone al día después.
- Si cambias cosas distintas en dos dispositivos, se conservan las dos. Si es el mismo dato, gana el último en sincronizar.
- **Desconectar** olvida el token en ese equipo. Tus datos se quedan en él y en GitHub.

### Si algo falla

| Mensaje | Solución |
| --- | --- |
| GitHub no acepta el token | Está mal copiado, caducado o revocado. Crea otro. |
| No se encuentra `lugh-datos` | Crea el repositorio o dale acceso al token. |
| El token no tiene permiso de escritura | Pon *Contents* en *Read and write*. |
| El repositorio es público | Hazlo privado en GitHub y vuelve a conectar. |

### Seguridad

El token se guarda sin cifrar en `cuenta.json`, junto a tus datos: no compartas ese archivo. Los datos tampoco van cifrados dentro del repositorio privado.

## Tus datos

Están en `%APPDATA%\Lugh\lugh.json` (Windows) y `~/.local/share/lugh/lugh.json` (Linux). El formato es el mismo en los dos sistemas.

## Compilar

`bash build-windows.sh` genera `Lugh.exe` y `./build-linux.sh` genera `Lugh-linux`. En Arch, para la versión de Linux basta con `sudo pacman -S --needed rust`.

## Licencia

El código está bajo la licencia de [`LICENSE`](LICENSE). La versión de Linux incluye la fuente Open Sans (licencia Apache 2.0, ver `assets/`).
