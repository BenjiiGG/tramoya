# Decisiones técnicas

Diciembre de 2026.

## Midulive: qué se examinó y qué se aprovecha

[Midulive](https://github.com/midudev/midulive) es una aplicación para macOS en Rust. Se leyó su código para conocer sus
funciones y su arquitectura.

- **Licencia**: GPL-3.0-only con términos adicionales de la sección 7: conservar el aviso «Based on Midulive by midudev» y
  usar nombre e icono propios en las versiones modificadas.
- **Lo específico de Apple** es casi todo el motor: ScreenCaptureKit y AVFoundation para capturar, Metal para componer y
  VideoToolbox para codificar. La interfaz usa una versión de GPUI adaptada a macOS.
- **Lo portable** (modelo de escenas, RTMP) es la parte pequeña y está escrito para ese motor.

Tramoya **no reutiliza código, nombre ni recursos** de Midulive. Es una implementación nueva que lo toma como referencia de
qué debe hacer un producto así.

## Motor: libobs, no uno propio

| | A. Motor propio con API nativas | B. libobs |
|---|---|---|
| Captura | WGC, DXGI, Media Foundation, WASAPI, PipeWire, X11, V4L2 | Hecha, y probada por millones de personas |
| Composición y sincronía | Todo por escribir | Hecha |
| Codificación | Media Foundation o NVENC, AMF, QSV y VAAPI por separado | NVENC, AMF, QSV, VAAPI y x264, con detección |
| Licencia | Libre elección | Obliga a GPL |
| Coste | Un motor por sistema que mantener | Seguir los cambios de versión de libobs |

**Se eligió B.** El objetivo es una aplicación fiable en dos sistemas; el motor propio habría consumido el proyecto entero.
La GPL encaja con el encargo.

- libobs se carga al arrancar (`libloading`), así que la aplicación compila sin sus cabeceras y puede decir con claridad
  que falta o que la versión no sirve. Se aceptan las versiones 32 y 33; cualquier otra se rechaza porque la forma de sus
  estructuras no está comprobada.
- En Windows se incluyen los binarios oficiales de OBS 33.0.3 sin su interfaz. En Linux se usa el paquete de la distribución.
- No se carga `rtmp-services`: al arrancar descarga una lista de internet. Lo sustituye un servicio propio, que además
  evita que la clave de emisión pase por los ajustes de libobs.
- `win-capture` también consulta obsproject.com en cada arranque, por una lista de avisos que aquí no se usa. No tiene un
  ajuste para evitarlo, así que se le indica un intermediario inexistente (`https_proxy`), que no afecta a nada más. Sin
  páginas web, Tramoya solo se conecta a los destinos en los que emites.
- Se graba con el MP4 híbrido de OBS: si el equipo se apaga a mitad, lo grabado se puede reproducir.

Para macOS habría que añadir una rama en `crates/engine/src/obs` (nombres de las fuentes de captura) y un paquete. Todo lo
demás es común.

## Interfaz: egui

Un solo binario en Rust, igual en Windows y en Linux (Wayland y X11), sin motor web. Publica un árbol de accesibilidad
(UI Automation y AT-SPI) por AccessKit, comprobado en Windows.

Se descartaron Tauri (WebKitGTK en Linux complica pasar vídeo a la ventana), Qt (dos lenguajes y una segunda biblioteca
grande) y GPUI (en Windows y Linux es más joven). A cambio, no parece una aplicación nativa del sistema.

## Consumo: que la ventana no se redibuje

Al principio, cada fotograma de la vista previa salía de la gráfica, pasaba por el procesador y volvía a ella, y cada
movimiento de un medidor redibujaba la ventana entera. Ahora, en Windows con DirectX 12:

- El motor pinta la vista previa en una ventana hija, debajo de la interfaz, que le deja un hueco transparente. El vídeo no
  sale de la gráfica.
- Los medidores son también ventanas hijas, y solo se repinta la barra que cambia.
- La interfaz solo se redibuja cuando cambia algo en ella.

Además, en Windows el hilo gráfico de libobs espera cada fotograma dando vueltas durante uno o dos milisegundos, y OBS
también lo paga: un 3 o 4 % de un núcleo sin hacer nada. Tramoya le encarga, con funciones públicas de libobs, una última
tarea por fotograma que duerme hasta medio milisegundo antes de la hora ([pacer.rs](../crates/engine/src/obs/pacer.rs)).

- Se descartó compilar una libobs modificada (habría que mantenerla) y cambiarle las llamadas a Windows en memoria (frágil, y
  sospechoso para los antivirus).
- Las marcas de tiempo del vídeo no cambian: libobs avanza siempre un intervalo exacto.
- Con el procesador lleno, un hilo que duerme puede tardar en volver. Por eso el gráfico tiene prioridad alta, y si aun así
  despierta muy tarde, se vuelve cinco segundos a la espera original.
- Depende del orden interno del bucle de libobs 33. Al cambiar de versión hay que repetir la medida. La variable de entorno
  `TRAMOYA_ESPERA_ORIGINAL=1` lo desactiva para comparar.

El codificador de sonido (AAC de FFmpeg) es ahora lo que más gasta al grabar. Hay ajustes más rápidos, que ahorrarían cerca
de un punto, pero no se han puesto: no tenemos cómo demostrar que suenen igual.

Sin DirectX 12, y en Linux, se sigue leyendo la imagen, pero al tamaño que se ve y solo si es distinta de la anterior.

Al grabar con NVENC se desactivan `lookahead` y `multipass`. Con calidad constante no mejoraban nada: en tres vídeos de
prueba, la calidad (PSNR) sale algo mejor y el archivo no crece. En directo se dejan como vienen. Se graba en H.264 y no en
HEVC porque, medido, no daba una ventaja clara y se reproduce en menos sitios.

## Una sola API de órdenes

```text
 ventana ──────────────┐
                       ├─► órdenes ─► estudio ─► motor (libobs)
 asistente ─► tramoya-mcp ─┘   validación, permisos,
     (stdio)   (canal local)   confirmaciones, registro
```

- `Command` es lo que puede pedir cualquiera: se valida igual venga de donde venga. `Admin` es lo que solo hace la persona
  (permisos, claves, carpetas, resolver confirmaciones) y no tiene representación en el canal, así que un asistente no puede
  ni formularlo.
- `tramoya-mcp` es un traductor sin privilegios. Los permisos se comprueban dentro de la aplicación, no en él.
- El canal es una tubería con nombre en Windows y un socket Unix en Linux, solo para la misma cuenta del sistema. No hay
  puertos.

## Límites de la protección

Lo que hace un asistente queda limitado por su código de acceso. No protege contra otro programa que se ejecute con tu misma
cuenta de usuario y quiera hacerte daño: ese programa ya puede leer tus archivos o grabar la pantalla por su cuenta.

## Dos lienzos a la vez

- El segundo es un `obs_canvas` de libobs con su propia salida de vídeo: las capturas se comparten y solo se compone y se
  comprime dos veces. Sus funciones tienen la misma firma en las versiones 32 y 33.
- El principal lleva la escena activa. `vertical_scene` enciende el segundo, que solo admite escenas verticales, y entonces
  el principal solo las que no lo son. Así, elegir una escena basta para saber a qué lienzo va.
- Cada destino guarda qué lienzo recibe. Si el segundo está apagado y la escena activa es vertical, la recibe del
  principal; si no, se rechaza la emisión: nunca se manda una imagen horizontal a un canal vertical.
- El audio es uno. Se graba solo el principal, para no necesitar otro codificador.
- Un asistente puede encender el lienzo y cambiar sus escenas, pero no qué recibe cada destino.
- libobs guarda por defecto las posiciones en proporción al lienzo principal: al activar una escena de otra orientación, las
  fuentes se movían. Tramoya le pide coordenadas absolutas.

## Páginas web: el navegador de OBS

- Se usa `obs-browser` (Chromium por medio de CEF), que ya resuelve transparencia, sonido y dibujo con la gráfica. Un
  WebView del sistema no da imagen con transparencia igual en Windows y en Linux. A cambio, el instalador pasa de 23 a
  149 MB, aun quitando los idiomas y los símbolos que sobran.
- Se carga con el motor, pero el navegador no arranca hasta la primera página permitida.
- `obs-browser` sirve los archivos del equipo en `http://absolute/`. Se comprobó que cualquier sitio podía abrirlos con una
  simple redirección, así que se retira ese acceso al arrancar, antes de crear ninguna página. Si no se puede retirar, no se
  abre ninguna. Por eso no hay HTML local.
- La página no puede controlar nada: el `window.obsstudio` que ofrece OBS queda en su nivel más bajo.
- El permiso va con la dirección exacta (se guarda su SHA-256) y no con el sitio: en muchos servicios cualquiera puede
  publicar una página.
- El sonido va a los altavoces y no a una pista propia: así se oye mientras se emite sin añadir otra ruta de monitorización.

## Otras decisiones reversibles

- El micrófono empieza silenciado.
- El mezclador es del proyecto, no de cada escena: cambiar de escena no cambia el sonido.
- Un cambio de lienzo con una grabación o un directo en marcha se rechaza, porque obligaría a cortar.
- Emitir en varios destinos usa un solo codificador por lienzo: las gráficas de consumo limitan cuántos puede haber a la vez.
  A cambio, todos los de un lienzo reciben la misma calidad, la del primero que empezó, hasta que se detienen todos.
- Cada destino tiene su conexión. Si uno falla o se corta, los demás siguen; no se reintenta solo después de darse por
  perdido, hay que pulsar «Reintentar».
- Un destino nuevo no queda marcado para emitir, salvo que sea el único.
- No hay un máximo de destinos: se enseña la subida que hace falta y decides tú.
- Una grabación admite duración. Los asistentes no saben esperar: Claude Code, al pedirle cinco segundos, la detenía al
  segundo. Ahora el tiempo lo cuenta Tramoya desde que el archivo empieza de verdad.
- La ventana avisa si el equipo no da abasto, a partir de un 0,5 % de fotogramas sin componer o sin codificar a tiempo.
- Nunca se sobrescribe una grabación: si el nombre existe, se añade un número.
