<img src="packaging/icon/tramoya-128.png" width="72" alt="">

# Tramoya

Estudio de grabación y directo para Windows y Linux que **tu asistente puede manejar, si quieres**. Captura pantalla,
ventanas, cámara y sonido, organiza escenas, graba en MP4 y emite por RTMP o RTMPS, en uno o en varios destinos a la vez,
también en horizontal y en vertical al mismo tiempo. Las alertas, el chat y cualquier otra página web se ponen encima como
una fuente más.

- Funciona por completo sin inteligencia artificial, sin cuenta y sin internet (para emitir o usar páginas web sí hace
  falta conexión).
- Un servidor MCP local permite que Claude Desktop, Claude Code o Codex la manejen con la suscripción que ya tienes. No
  hacen falta claves de API de modelos.
- Cada asistente tiene sus permisos. Emitir en público lo confirmas siempre tú, en la aplicación.

## Estado

| | Windows 11 | Linux |
|---|---|---|
| Pantalla, ventana, imagen, texto y color | comprobado | escrito, sin comprobar |
| Audio del sistema y medidores | comprobado | escrito, sin comprobar |
| Grabación MP4 (H.264 y AAC) | comprobado | escrito, sin comprobar |
| Emisión RTMP, en uno o varios destinos, y reconexión | comprobado con servidores locales | escrito, sin comprobar |
| Horizontal y vertical a la vez | comprobado con servidores locales | escrito, sin comprobar |
| Páginas web como fuente | comprobado, también con páginas de internet | escrito, sin comprobar |
| Emisión RTMPS | conexión cifrada con Twitch y YouTube comprobada; **emitir con una cuenta, sin comprobar** | escrito, sin comprobar |
| Cámara y micrófono | comprobado con una cámara y un cable de audio virtuales | escrito, sin comprobar |
| Atajos globales | comprobado, sin pulsar las teclas de verdad | escrito, sin comprobar |
| Escenas, mezclador, proyectos, atajos de la ventana | comprobado | pruebas automáticas, sin ejecutar allí |
| Control por asistentes (MCP) | comprobado con Claude Code y Codex; **Claude Desktop, sin comprobar** | pruebas automáticas, sin ejecutar allí |
| Instalador | comprobado | escrito, sin comprobar |

El detalle, con fechas y medidas, está en [docs/verificacion.md](docs/verificacion.md). Las diferencias entre sistemas, en
[docs/plataformas.md](docs/plataformas.md).

## Consumo

En nuestras medidas en Windows, Tramoya usa de media **entre un 21 % y un 52 % menos de procesador que OBS Studio 33.0.3**,
cuyo motor lleva dentro, con la misma escena y sin perder fotogramas. Usa la misma memoria RAM o algo menos, pero reserva más
memoria privada.

| 1080p a 30 fps, con sonido | Tramoya | OBS | Cada uno solo | Los dos a la vez | RAM en uso | Memoria privada |
|---|---|---|---|---|---|---|
| Color fijo, sin grabar | 4,6 % (4,3–4,7) | 8,6 % (8,0–9,1) | −47 % | −52 % | 175 / 176 MB | 285 / 199 MB |
| Color fijo, grabando | 10,4 % (9,4–11,0) | 16,7 % (15,7–18,6) | −38 % | −37 % | 287 / 346 MB | 527 / 526 MB |
| Página web animada, sin grabar | 19,3 % (17,4–21,4) | 26,7 % (24,4–31,0) | −28 % | −21 % | 513 / 511 MB | 536 / 438 MB |
| Página web animada, grabando | 23,5 % (22,2–24,5) | 33,1 % (30,4–38,1) | −29 % | −24 % | 631 / 683 MB | 779 / 746 MB |

Procesador: porcentaje de **un** núcleo de un Ryzen 9 5950X, que tiene 16, contado en ciclos e incluyendo los procesos del
navegador. Las dos primeras columnas son con cada programa solo: media, mínimo y máximo de tres pasadas de 16 segundos. La
memoria (Tramoya / OBS) es de una pasada. OBS lleva sus ajustes de fábrica para NVENC. Es un solo equipo y son escenas
sencillas: con una página pesada o en otro ordenador, la diferencia puede ser menor. Entre pasadas sueltas también baja: la
peor de Tramoya con la página sin grabar quedó un 12 % por debajo de la mejor de OBS.

De dónde sale la diferencia: [docs/decisiones.md](docs/decisiones.md#consumo-que-la-ventana-no-se-redibuje).

## Páginas web

En **+ Fuente › Página web…**, pega la dirección que te da tu servicio de alertas o de chat. Lo transparente de la página
deja ver lo que hay detrás. Qué permisos tiene, cómo suena y sus límites están en
[docs/plataformas.md](docs/plataformas.md#páginas-web).

## Instalar

El instalador de Windows se descarga en [Releases](https://github.com/BenjiiGG/tramoya/releases). El paquete de Linux aún no
está publicado: se genera con `cargo xtask package` ([Compilar](#compilar)).

- **Windows 11 de 64 bits** (10 desde la compilación 1903, sin comprobar): abre `Tramoya-0.1.0-windows-x64.exe`. No pide administrador. Como no está firmado,
  SmartScreen avisará la primera vez.
- **Ubuntu 26.04, Debian 14 o equivalentes**: `sudo apt install ./tramoya_0.1.0_amd64.deb`. Usa el OBS Studio 32 o 33 de la
  distribución; las anteriores traen una versión demasiado antigua.

## Conectar un asistente

En Tramoya, **Asistentes › Conectar un asistente**. Elige cuál, marca los permisos y copia la configuración que aparece:
lleva un código propio de ese asistente, que solo se enseña una vez. Los pasos de cada uno, qué puede hacer y qué pasa con
ChatGPT están en [docs/asistentes.md](docs/asistentes.md).

Después puedes pedir, por ejemplo:

> Crea una escena para programar con la pantalla y mi cámara abajo a la derecha.

> Prepara el directo y enséñame una vista previa antes de emitir.

Si tu asistente no admite MCP, pídele que escriba las escenas en JSON y pégalas en **Proyecto › Importar o exportar escenas**.
Verás el resultado antes de aplicarlo. Formato y ejemplos: [docs/escenas-json.md](docs/escenas-json.md).

## Compilar

Hace falta [Rust](https://rustup.rs) 1.95 o posterior.

**Windows**, con las herramientas de C++ de Visual Studio y [OBS Studio 33](https://obsproject.com) instalado (o su `.zip`,
indicando la carpeta con `--obs`). Solo se leen sus archivos:

```powershell
cargo xtask stage
stage\bin\64bit\tramoya.exe
```

**Ubuntu 26.04**:

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev libxkbcommon-dev obs-studio
cargo run
```

Pruebas e instalador (en Windows necesita [NSIS 3](https://nsis.sourceforge.io)):

```sh
cargo test --workspace
cargo xtask package
```

## Repositorio

| Carpeta | Contenido |
|---|---|
| `crates/model` | Escenas, proyectos, validación, guardado y formato de intercambio |
| `crates/obs-sys` | Enlace mínimo con libobs, que se carga al arrancar |
| `crates/engine` | Interfaz `Engine`, su versión real con libobs y una simulada para pruebas |
| `crates/core` | Órdenes, permisos, confirmaciones, registro y canal local |
| `crates/app` | La aplicación de escritorio |
| `crates/mcp` | El servidor MCP (stdio) |
| `crates/xtask` | Preparación y empaquetado |

Por qué es así: [docs/decisiones.md](docs/decisiones.md).

## Licencia

[GPL-3.0-or-later](LICENSE). Usa libobs, el motor de OBS Studio (GPL-2.0-or-later). No es un producto de OBS Project ni de
Midulive, ni está respaldado por ellos. Créditos y fuentes: [NOTICE](NOTICE).
