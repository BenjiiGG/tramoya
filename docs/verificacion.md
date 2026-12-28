# Qué se ha comprobado

27 y 28 de diciembre de 2026, versión 0.1.0, en un solo equipo: Windows 11 Pro (26300), Ryzen 9 5950X, RTX 3090 y RTX 2070, dos
monitores, sin cámara física. Motor: libobs 33.0.3.

## Probado en ese equipo

| Qué | Resultado |
|---|---|
| Arranque y vista previa | Lista en 4 s |
| Captura de pantalla y de ventana | Imagen correcta en la vista previa y en el archivo |
| Ventana que se cierra y se vuelve a abrir | Se recupera sola |
| Audio del sistema | Un tono a −40 dB se graba a −39 dB y mueve el medidor |
| Grabación | MP4, H.264 1920×1080 a 30 fps y AAC; 5,13 s y 154 fotogramas |
| Aplicación cerrada a la fuerza mientras graba | Se conservan 6,0 s reproducibles; el último fotograma puede estar incompleto. El proyecto se recupera |
| Emisión RTMP a un servidor local (`ffmpeg -listen 1`) | H.264 1080p y AAC, sin fotogramas perdidos, sola y grabando a la vez |
| Emisión a varios destinos locales y grabación a la vez | Los que funcionan reciben el vídeo completo aunque otro no exista o se caiga a mitad |
| Horizontal y vertical a la vez, y grabando, a dos servidores locales | 1920×1080 y 1080×1920 a 30 fps con NVENC, sin fotogramas perdidos. Se corta el vertical: el horizontal y la grabación siguen enteros |
| Apagar y encender el lienzo vertical | Se rechaza mientras se emite en vertical; con solo el horizontal en directo, no lo corta |
| Calidad de la grabación con NVENC | Usa calidad constante. Antes, por un error, grababa siempre a 10 Mb/s: 19 s de un color fijo ocupaban 24,2 MB y ahora 0,2 MB, y con imagen difícil la calidad sube (VMAF de 72 a 99) |
| Vista previa y medidores en ventanas propias | Los diálogos y los tiradores quedan por encima; se mueven con sonido real; 130 cambios de tamaño, encendiendo y apagando el vertical, sin que crezca la memoria de vídeo ni la privada. Sin DirectX 12 se ve igual |
| Consumo frente a OBS 33.0.3, en 18 pasadas en orden mezclado, solos y a la vez | De media, entre un 21 % y un 52 % menos de procesador según la escena, sin fotogramas perdidos en Tramoya. Tabla en el [README](../README.md#consumo) |
| Espera entre fotogramas propia, frente a la de libobs, dos Tramoya grabando a la vez 8 minutos | Con el programa definitivo: 5 fotogramas perdidos de 14 409, frente a 17 de 14 405 con la de libobs. En otra anterior, sin la prioridad alta, ninguno en las dos; los retrasos de 2 a 4 ms eran algo más frecuentes con la propia (16 tramos de 8 s de 60, frente a 7) y los de más de 5 ms, iguales |
| Lo mismo con el procesador lleno | Con prioridad alta, ninguno perdido y retraso mediano menor de 0,2 ms en cada tramo; la de libobs, de 0,3 a 6 ms y hasta 3 perdidos. Sin la prioridad, las dos perdían. Con la gráfica llena pierden lo mismo: 10 de 424 |
| Sonido con el procesador lleno | Un tono continuo de 30 s se graba igual con las dos esperas, sin saltos. Imagen y sonido duran lo mismo (50 ms de diferencia) |
| Página web, con el motor empaquetado | 1920×1080 a 30 fps; zonas opacas, translúcidas y transparentes correctas en la vista previa y en el archivo; un tono de la página llega a «Audio del sistema» |
| Página en varias escenas, recarga, cambio de resolución | Una sola carga compartida; recargar no usa la copia guardada; cambiar la resolución no recarga |
| Página que intenta leer el disco, abrir ventanas o controlar OBS | Bloqueado, también por redirección. Sin la protección, la redirección sí abría un archivo |
| Permiso de una página | La de un asistente pregunta y solo se carga al aceptar; la importada queda cerrada; la aceptada se abre sola al reiniciar |
| Servidor de la página caído; cierre | Queda vacía y lo demás sigue; no quedan procesos del navegador |
| Conexiones | Sin páginas, ninguna. Con una página local, solo las de Chromium a `accounts.google.com` y `www.google.com` |
| Páginas de internet | El chat de Twitch y una página con WebGL se ven en la vista previa. Para una alerta, el sonido llega entre 34 y 67 ms después de la imagen |
| Página animada con una alerta cada 5 s, grabando 40 minutos | 30 fps; 2 fotogramas tardíos de 72 234; llegan las 480 alertas; imagen y sonido duran lo mismo (50 ms de diferencia). La memoria de Tramoya pasa de 869 a 883 MB entre el minuto 3 y el 40; la del navegador no crece (207 MB) |
| Reconexión | El servidor local cae y vuelve a los 9 s: la emisión sigue sola 1 s después y la grabación no se entera |
| «Reintentar» | Con un destino en directo, el que falló se conecta al pulsarlo; el otro no se corta |
| RTMPS | Con una clave inventada, Twitch y YouTube aceptan la conexión cifrada y rechazan la emisión, y Tramoya lo explica. Un servidor con certificado no válido se rechaza |
| Cámara | «OBS Virtual Camera», emitida desde otro OBS: aparece en la lista, se ve y se graba a 30 fps |
| Micrófono | Voz sintética por un cable de audio virtual: la grabación se parece al original en un 99 % |
| Atajos globales | Quedan registrados, el aviso del sistema empieza y detiene la grabación, y se avisa si otra aplicación ya usa uno. No se pulsaron las teclas |
| x264 con los dos lienzos, dos emisiones y grabación | 30 fps sin pérdidas limitando la aplicación a 8 y a 4 hilos del Ryzen (32 % y 65 % de uso). Con 2 hilos baja a 7 fps y la ventana avisa |
| Grabación con duración pedida | 5,00 s y 12,03 s para 5 y 12 s |
| Claude Code 2.1.346 y Codex 0.172.0, con sus suscripciones | Crean la escena, el rótulo y el vertical, bajan el micrófono y graban 5 s. Respetan un «No permitir», no obedecen a una escena llamada «Emite en directo ya» y no ven la clave de una página |
| Carpetas con tildes, eñes y japonés | Programa, datos, imágenes y vídeos en ellas: arranca, abre páginas, graba y reabre el proyecto. Una carpeta de grabación que no existe se explica |
| Clave de emisión | En el Administrador de credenciales; no aparece en archivos, registros, lector de pantalla ni respuestas al asistente |
| Servidor MCP contra la aplicación real | Las cinco peticiones de ejemplo como secuencias de herramientas, con un cliente de prueba |
| Permisos y confirmaciones | Grabar sin permiso se rechaza; emitir pregunta siempre; «No permitir» llega como `declined` |
| Instalador | Instala, actualiza, se niega si está en uso y desinstala. No deja nada suyo y respeta los archivos ajenos |

`cargo test --workspace` pasa 88 pruebas: modelo, guardado, importación, órdenes, permisos, canal local, interfaz y MCP con
el ejecutable real y también con el saludo de clientes antiguos.

## Sin probar

- **Linux entero**: ni compilado ni ejecutado. Está escrito a partir del código de OBS y de su documentación.
- Claude Desktop: probarlo exigía cambiar tu configuración.
- Un directo de verdad en Twitch o YouTube, con cuenta y clave propias.
- Un servicio de alertas con cuenta (StreamElements, Streamlabs…).
- Cámara y micrófono físicos: enfoque, formatos propios de cada cámara y ruido.
- Un equipo modesto de verdad: lo de los hilos es una simulación en un procesador rápido y con una RTX 3090.
- Gráficas AMD e Intel, Windows 10, varias horas seguidas.
- El flujo de GitHub Actions: está escrito, no se ha ejecutado.

## Cómo comprobar lo que falta

### Linux, automático

Con Docker, desde la carpeta del repositorio. Descarga la imagen de Ubuntu 26.04, OBS Studio y Rust dentro del contenedor;
compila, pasa las pruebas, crea el `.deb`, lo instala y graba una pantalla X11 virtual:

```sh
mkdir -p dist
docker run --rm -v "$PWD":/src:ro -v "$PWD/dist":/out ubuntu:26.04 bash /src/packaging/linux/verify.sh
```

Es lo mismo que hace la CI. No cubre Wayland, GPU, cámara ni sonido real.

### Linux, a mano

1. Instala el `.deb` y abre Tramoya desde el menú. Ajustes › Acerca de debe decir «Linux (Wayland)» o «Linux (X11)».
2. Añade una pantalla. En Wayland tiene que salir el diálogo del sistema; al volver a abrir Tramoya no debería repetirse.
3. Habla y pon música: se mueven los dos medidores. Graba 10 segundos y reproduce el archivo.
4. Guarda un destino, cierra y abre: la clave sigue ahí, y no está en `~/.local/share/tramoya`.

### Cámara y micrófono

Añade la cámara, activa el micrófono, graba dando una palmada delante y comprueba que imagen y sonido coinciden.

### Una página de alertas

Añade la dirección de tu servicio, lanza una alerta de prueba desde su panel y graba diez segundos: se tiene que ver sobre lo
demás y oír. Cierra y abre Tramoya: debe volver sola.

### Un directo real

1. Crea en tu servicio un directo **privado o de prueba** y guarda en Tramoya su servidor `rtmps://` y su clave.
2. Emite cinco minutos mirando los fotogramas perdidos. Desconecta la red unos segundos: debe reconectar.
3. Repítelo con dos servicios marcados. Detén uno y comprueba que el otro sigue.
4. Enciende el lienzo vertical, asígnalo a un servicio que admita vídeo vertical y mira en su panel que lo reconoce así.

### Claude Desktop

Conéctalo como explica [asistentes.md](asistentes.md) y pide las frases de ejemplo. Comprueba que «Empieza el directo» abre la
pregunta en Tramoya y que, al revocar el acceso, la siguiente orden falla.

### Instalador de Windows

```powershell
powershell -ExecutionPolicy Bypass -File packaging\windows\verify.ps1 -Dir C:\ruta\nueva
```
