<p align="center">
  <img src="assets/logo.svg" width="96" alt="MilliMouse logo">
</p>

<h1 align="center">MilliMouse</h1>

<p align="center">
  <b>El ratón cruza entre monitores según su tamaño real, no según sus píxeles.</b><br>
  <i>Your mouse crosses between monitors by physical distance, not pixels.</i>
</p>

<p align="center">
  <a href="https://github.com/millachorda/millimouse/releases/latest"><img alt="Descargar" src="https://img.shields.io/github/v/release/millachorda/millimouse?label=descargar&color=6366f1"></a>
  <a href="https://github.com/millachorda/millimouse/actions"><img alt="CI" src="https://github.com/millachorda/millimouse/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-22d3ee">
  <img alt="Rust" src="https://img.shields.io/badge/hecho%20en-Rust-orange">
</p>

<p align="center">
  <img src="docs/screenshot.png" width="860" alt="Ventana de ajustes de MilliMouse"><br>
  <sub>Dos monitores de 27": mismo tamaño en la mesa, pero 3840 frente a 1920 píxeles de ancho. MilliMouse los dibuja (y mueve el ratón) por su tamaño real.</sub>
</p>

## El problema

Si tienes dos monitores de 27", uno 4K y otro 1080p (como en la captura), los dos miden lo mismo sobre la mesa, pero Windows los une **por píxeles**: el borde del 4K mide 2160 px y el del otro 1080 px. Cuando mueves el ratón de uno a otro, salta a una altura que no tiene nada que ver con la que tenías, y la mitad inferior del 4K no lleva a ninguna parte.

MilliMouse coloca tus pantallas **en milímetros**, tal como están en tu mesa. El cursor sale de una pantalla y entra en la otra exactamente a la misma altura física.

## Funciones

- **Detección automática** del tamaño físico y del modelo de cada monitor (EDID), con aviso si el dato falta o no es creíble.
- **Calibración con una tarjeta**: dibuja una tarjeta bancaria o un DNI a tamaño real; ajústala hasta que coincida con la tuya.
- **Editor visual a escala real**: arrastra las pantallas para que coincidan con tu mesa; se ajustan solas a los bordes. Las **zonas de cruce** se marcan en verde.
- **Huecos entre marcos**: si separas las pantallas, el cursor salta el hueco en línea recta.
- **Cruce por esquinas**, **bucle horizontal** y **bucle vertical** opcionales.
- **Icono en la bandeja**: abrir ajustes, activar/desactivar, salir.
- **Atajo de rescate** `Ctrl+Alt+Shift+M`: activa o desactiva al instante.
- **Funciona también sobre ventanas de administrador**: se ejecuta con permisos elevados mediante una tarea programada, sin aviso UAC en cada arranque.
- **Se actualiza sola**: una vez al día consulta las releases de este repositorio en GitHub; si hay una versión nueva, descarga el instalador, comprueba su SHA-256 y se reinstala en silencio. Se puede desactivar en *General* ("Actualizar automáticamente"). No envía ningún dato tuyo: solo una petición a `api.github.com`.
- **Pausas automáticas**: con juegos a pantalla completa y con las aplicaciones que excluyas. También se aparta cuando otra aplicación confina el cursor. (La pausa en pantalla completa también salta con un vídeo o una presentación a pantalla completa; puedes desactivarla en *General*.)
- **Los cambios se aplican al momento**, con "Deshacer cambios" para volver atrás.
- En **español o inglés** según el idioma de Windows.
- **Iniciar con Windows**, configuración en `%APPDATA%\MilliMouse\config.toml` y se recuerdan las pantallas desconectadas (portátil + dock).
- Un único `.exe` de ~5 MB, sin dependencias.

## Instalación

1. Descarga `MilliMouse-Setup-x.y.z.exe` desde [Releases](https://github.com/millachorda/millimouse/releases/latest).
2. Ejecútalo. Pide permisos de administrador **una sola vez**: instala en *Archivos de programa* y crea una tarea programada "MilliMouse" que arranca la app elevada. Así Windows le deja mover el ratón también sobre ventanas de administrador. La primera vez se abre la ventana de ajustes.
3. Comprueba que las pantallas están como en tu mesa. Los cambios se aplican solos; pulsa **Cerrar** al terminar.

MilliMouse queda en la bandeja del sistema. Clic en el icono para los ajustes; clic derecho para el menú.

> **Aviso de SmartScreen**: el instalador aún no está firmado digitalmente, así que Windows puede mostrar "Windows protegió su PC". Pulsa *Más información → Ejecutar de todas formas*. Puedes compilarlo tú mismo desde el código (abajo) o comprobar que el instalador lo genera la CI pública de este repositorio.

> **¿Y la opción de Windows 11 "Facilitar el movimiento del cursor entre pantallas"?** Solo evita que el cursor se quede atascado en las esquinas; sigue uniendo las pantallas por píxeles. MilliMouse corrige la altura y la posición del salto según el tamaño real.

## Cómo funciona

- Un hook de ratón de bajo nivel (`WH_MOUSE_LL`) corre en su propio hilo y mantiene el cursor en la pantalla actual con `ClipCursor`.
- Cuando empujas contra un borde, la posición se convierte a milímetros, se busca la pantalla que hay físicamente allí y el cursor se coloca en el punto equivalente.
- Si otra aplicación (un juego, una máquina virtual) confina el cursor, MilliMouse no la toca.
- Un vigilante reinstala el hook si Windows lo retira, y el cursor nunca se queda recortado si la app se cierra o falla.
- Los movimientos inyectados por software (tabletas, escritorio remoto, Barrier, Mouse without Borders) se siguen pero no se reasignan.

Toda la lógica de colocación y cruce es pura y está cubierta por tests en [`src/layout.rs`](src/layout.rs).

## Compilar

Necesitas Rust con el toolchain MSVC.

```powershell
cargo build --release
cargo test
```

El instalador se genera con [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
iscc installer\millimouse.iss
```

## Probado en

| Equipo | Resultado |
| --- | --- |
| Windows 11, 2 monitores de 27" (4K 163 ppp + 1080p 82 ppp), lado a lado, **escalado mixto 150 % + 100 %** | Detección EDID, editor, recorte y salida limpia comprobados |

Aún sin probar en: 3 o más monitores, monitor girado y portátil con dock. La lógica de esos casos está cubierta por tests, pero si lo pruebas, abre un *issue* con tu resultado.

## English

MilliMouse makes the mouse cross between monitors of different sizes and pixel densities by **physical distance**, like on your desk, instead of by pixels. It reads each monitor's real size from its EDID (or lets you calibrate it with a bank card held against the screen), lets you arrange the screens at real scale, and runs from the system tray with a global rescue shortcut (`Ctrl+Alt+Shift+M`). It runs elevated through a scheduled task (one UAC prompt at install, none afterwards), so it also works over administrator windows, updates itself from this repository's releases (SHA-256 checked, can be turned off), and steps aside automatically for full-screen games and apps you exclude. The interface follows your Windows language (English or Spanish).

Install it from [Releases](https://github.com/millachorda/millimouse/releases/latest) (asks for admin rights once, at install). The installer is not code-signed yet, so SmartScreen may warn you: choose *More info → Run anyway*, or build it from source with `cargo build --release`.

## Créditos

Inspirado por [LittleBigMouse](https://github.com/mgth/LittleBigMouse) de mgth. MilliMouse es una implementación independiente escrita desde cero en Rust; no comparte código con él.

## Licencia

[MIT](LICENSE)
