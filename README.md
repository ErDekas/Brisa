# Brisa

Terminal ligera al estilo Warp para **Windows**, escrita en Rust **sin ninguna dependencia**: solo la librería estándar y llamadas directas a la API de consola de Win32 (`kernel32`). También compila en Linux y macOS.

## Requisitos

- Windows 10 1809 o posterior, o Windows 11.
- Recomendado: **Windows Terminal**, que ya viene en Windows 11. También funciona en la consola clásica.
- Rust: https://rustup.rs. Con la opción por defecto (MSVC) necesitas las *Build Tools de Visual Studio*, y rustup te ofrece instalarlas.

## Compilar y ejecutar

```powershell
cd brisa
cargo build --release
.\target\release\brisa.exe
```

El `.exe` queda en `target\release\brisa.exe`. Puedes copiarlo a cualquier carpeta del PATH.
El icono es `assets/brisa.ico`; se incrusta en el `.exe` al compilar en Windows (`build.rs` + `winresource`).

> El ejecutable usa `vcruntime140.dll`, que casi todos los Windows tienen. Si quieres un `.exe` totalmente independiente a cambio de algo más de tamaño, compílalo así:
> `$env:RUSTFLAGS="-C target-feature=+crt-static"; cargo build --release`

### Usarla como perfil de Windows Terminal

En Configuración → Agregar un perfil nuevo → Línea de comandos, pon la ruta a `brisa.exe`.

## Qué intérprete ejecuta los comandos

Por defecto, **cmd.exe**, que es instantáneo. Para usar PowerShell, define `BRISA_SHELL`:

```powershell
setx BRISA_SHELL pwsh          # PowerShell 7
setx BRISA_SHELL powershell    # Windows PowerShell 5
setx BRISA_SHELL "C:\Program Files\Git\bin\bash.exe"   # Git Bash
```

Abre una ventana nueva después de `setx`. Ten en cuenta que PowerShell tarda unos 200–400 ms en arrancar con cada comando.

## Qué hace

- **Bloques**: cada comando aparece con un separador, el directorio, la rama de git, la hora y el comando resaltado. Al final se muestra ✓ o ✗, el código de salida y la duración.
- **Sugerencias del historial** en gris mientras escribes: `→` o `Fin` la aceptan entera, `Ctrl+→` palabra a palabra.
- **Resaltado**: comando en verde si existe (PATH + PATHEXT, comandos internos de cmd, alias y cmdlets de PowerShell) y en rojo si no. Opciones (`/x`, `-x`) en cian, cadenas en amarillo, operadores en magenta.
- **Autocompletado con menú** (`Tab` / `Shift+Tab`) de comandos, rutas con `\`, unidades y nombres con espacios entre comillas, como en cmd.
- **Panel de historial** con filtro en vivo (`Ctrl+R`).
- Programas interactivos (vim, ssh, python, node…) funcionan con normalidad.
- `Ctrl+C` interrumpe el comando en curso sin cerrar brisa.
- Historial en `%USERPROFILE%\.brisa_history`.

## Atajos

| Tecla | Acción |
|---|---|
| `Enter` | ejecutar / elegir del menú |
| `Tab`, `Shift+Tab` | completar / moverse por el menú |
| `↑` `↓` | historial (o moverse por el menú) |
| `Ctrl+R` | buscar en el historial |
| `→`, `Fin` | aceptar la sugerencia |
| `Ctrl+←/→` | moverse por palabras |
| `Ctrl+A` / `Ctrl+E` | inicio / fin de línea |
| `Ctrl+W`, `Ctrl+U`, `Ctrl+K` | borrar palabra / hasta el inicio / hasta el final |
| `Ctrl+L` | limpiar pantalla |
| Ratón: arrastrar | seleccionar texto (también fuera de la ventana: se desplaza solo) |
| Doble clic | seleccionar una palabra |
| `Ctrl+C` con texto seleccionado | copiarlo (sin selección, interrumpe el comando) |
| `Ctrl+Shift+C`, `Ctrl+Insert` | copiar la selección o, si no hay, la salida del último bloque |
| `Ctrl+V`, `Ctrl+Shift+V`, `Shift+Insert` | pegar |
| Clic derecho | copiar la selección o, si no hay, pegar |
| `Ctrl+C` | cancelar la línea o interrumpir el comando |
| `Ctrl+D` | salir (con la línea vacía) |

## Comandos internos

Cada comando se ejecuta en un proceso aparte, así que brisa gestiona estos comandos por su cuenta para que sus efectos se mantengan durante la sesión:

- `cd`, `chdir`, `cd..`, `cd /d D:\ruta`, `D:`, `cd -`, `cd ~`
- `set NOMBRE=valor` (cmd), `$env:NOMBRE = "valor"` (PowerShell), `export NOMBRE=valor`
- `cls` / `clear`, `history`, `exit`

Las variables `%VAR%`, `$env:VAR` y `$VAR` se expanden en `cd`.

## Alias y funciones

```text
alias ll=dir /w                crea (o cambia) un alias y lo guarda en brisa.toml
alias mkcd=mkdir $1 && cd $1   una "función": $1…$9 son los argumentos, $* todos
alias                          lista los alias
alias ll                       muestra uno
unalias ll                     lo borra (también del archivo)
```

Se expanden antes de ejecutar, tanto en cmd como en PowerShell, y también el comando que va
tras `|`, `;` o `&&`. Si no usas `$1`…, los argumentos que escribas se añaden al final
(`ll src` → `dir /w src`). Un alias puede llamar a un comando con su mismo nombre
(`ls=ls --color`). En el historial queda lo que escribiste, no la expansión.

También puedes escribirlos a mano en `brisa.toml`:

```toml
[alias]
ll = "dir /w"
gs = "git status -sb"
mkcd = "mkdir $1 && cd $1"
```

## Si ves cuadraditos en lugar de símbolos

La consola clásica con la fuente Consolas no tiene ❯ ✓ ✗. Hay dos soluciones: usar Windows Terminal, o activar el modo solo ASCII:

```powershell
setx BRISA_ASCII 1
```

## Limitaciones

- No carga perfiles ni alias de tu shell (`$PROFILE`, `doskey`), porque cada comando se lanza con `-NoProfile` o `/D` para que arranque rápido.
- Las funciones y variables definidas dentro de un comando no pasan al siguiente, salvo las de la sección anterior.

## Si brisa se cierra sola

Si ocurre un error interno, brisa muestra un aviso y guarda los detalles en `%USERPROFILE%\.brisa\crash.log`. Adjúntalo si reportas el problema.
