# Tramoya en Windows

La aplicación detecta al arrancar qué puede hacer cada equipo y lo enseña en Ajustes › Acerca de. Lo que no está no aparece
como si funcionara.

| | Qué usa |
|---|---|
| Pantalla | DXGI o Windows Graphics Capture |
| Ventana | Windows Graphics Capture |
| Cámara | DirectShow |
| Micrófono y audio del sistema | WASAPI |
| Codificación por GPU | NVENC, AMF, QSV |
| Páginas web | Chromium 150, incluido |
| Claves de emisión | Administrador de credenciales |

## Límites

- Una ventana minimizada no envía imagen.
- Los programas que protegen su contenido (vídeo con DRM, algunos gestores de contraseñas) salen en negro.
- El instalador no está firmado.
- La vista previa que no pasa por el procesador necesita DirectX 12. Sin él funciona igual, pero gasta más.

## Varios destinos a la vez

El vídeo se comprime una sola vez, así que añadir destinos no carga más la gráfica ni el procesador, pero **sí la
conexión**: con 6000 kbps, tres destinos necesitan unos 18,5 Mb/s de subida. Todos reciben la
misma calidad; si un servicio pone un límite más bajo, baja la tasa para todos.

Antes de emitir en varios sitios, comprueba que las condiciones de cada servicio lo permiten.

## Horizontal y vertical a la vez

1. En la lista de escenas, marca **Lienzo vertical a la vez**. Si no tienes ninguna escena vertical, se crea a partir de la
   actual, con las fuentes recolocadas. Se ven los dos lienzos; pulsa en uno para editarlo.
2. En **Ajustes › Emisión**, pulsa «Cambiar» en cada destino y elige si recibe el lienzo principal o el vertical.

Son dos vídeos distintos: la gráfica comprime dos (tres si además grabas). El sonido es el mismo en ambos y se graba solo el
horizontal. Mientras emites en vertical no se puede apagar ese lienzo, pero sí cambiar de escena en los dos.

## Si el vídeo va a tirones

Mientras grabas o emites, la barra de arriba avisa: «% perdido en la red» es de la conexión, y «% de fotogramas saltados», del
equipo. Para lo segundo, baja los fotogramas por segundo, apaga el lienzo vertical o elige un codificador de la tarjeta
gráfica. Con x264, dos lienzos y una grabación necesitan más de dos hilos de un procesador rápido.

## Páginas web

Alertas, chat, marcadores o cualquier página `http://` o `https://`, dibujada con el navegador de OBS.

- **Permiso.** Las que añades tú se abren sin más. Las que propone un asistente te preguntan antes, con la dirección completa.
  Las que llegan en un JSON o en un proyecto de otro equipo se quedan cerradas hasta que pulsas «Permitir esta página». El
  permiso es para esa dirección exacta y se guarda en este equipo, no en el proyecto.
- **Claves.** Muchas direcciones de alertas llevan una clave. Tramoya enseña solo el sitio (`https://sitio/…`) en la ventana,
  en el registro y a los asistentes. La dirección completa sí está en el proyecto, en el historial del navegador, que
  se guardan en tu carpeta de datos, y en lo que copias o exportas: trátalos como privados.
- **Resolución.** Es el tamaño al que se dibuja la página; su hueco en la escena la amplía o la reduce. «Como su hueco» los
  iguala y es lo más nítido.
- **Sonido.** Sale por los altavoces y se graba y se emite con «Audio del sistema», unos 50 ms después de la imagen. No tiene
  control propio en el mezclador.
- **No se puede pulsar dentro.** Si la página enseña un aviso de cookies o pide entrar, ahí se queda: el chat de Twitch
  abierto tal cual lo hace. Usa la dirección para emisiones que da tu servicio de alertas o de chat.
- **Al cambiar de escena** la página sigue abierta, para no perder alertas. La misma dirección con la misma resolución en
  varias escenas, o en los dos lienzos, es una sola página.
- **Archivos HTML del equipo**: no se abren. Sírvelos con un servidor local y usa `http://localhost:…`. Una página tampoco
  puede leer tus archivos: se le ha retirado al navegador de OBS el acceso al disco.
- **Riesgo.** La página ejecuta código en tu equipo y OBS usa Chromium sin su aislamiento de procesos (*sandbox*). Añade solo
  sitios en los que confíes.
- **Conexiones propias.** Mientras hay una página abierta, Chromium consulta por su cuenta `accounts.google.com` y
  `www.google.com`, sin sesión y sin decir qué páginas usas. No se ha encontrado un ajuste que lo evite. Sin páginas web, el
  navegador ni siquiera arranca.
- **Consumo.** En el equipo de pruebas, unos 230 MB de memoria con una página sencilla.

## Fuera de esta versión

Grabar también el vertical, transiciones, filtros y otros sistemas.
