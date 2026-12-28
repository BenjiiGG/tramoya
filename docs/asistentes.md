# Usar Tramoya desde un asistente

Tramoya incluye `tramoya-mcp`, un servidor [MCP](https://modelcontextprotocol.io) local. El asistente lo lanza y habla con
él por la entrada y la salida estándar; él habla con la aplicación por un canal interno del equipo. No abre puertos, no usa
internet y no necesita claves de API de modelos: consume los mensajes de tu suscripción, como cualquier conversación.

Tramoya tiene que estar abierta.

## Conectarlo

En Tramoya: **Asistentes › Conectar un asistente**, elige la aplicación, marca los permisos y pulsa «Crear acceso». Copia la
configuración que aparece. Lleva un código que identifica a ese asistente y no se vuelve a mostrar.

### Claude Desktop

1. **Settings › Developer › Edit Config**. Abre siempre el archivo desde ahí: la ruta cambia según cómo se instaló.
2. Pega el bloque. Si ya hay un `mcpServers`, añade dentro solo la parte `tramoya`.
3. Cierra Claude Desktop del todo, también desde el icono de la bandeja, y ábrelo de nuevo.

Ejemplos: [Windows](../examples/asistentes/claude_desktop_config.windows.json),
[Linux](../examples/asistentes/claude_desktop_config.linux.json).
[Documentación oficial](https://modelcontextprotocol.io/docs/develop/connect-local-servers).

### Claude Code

Ejecuta la orden que enseña Tramoya (`claude mcp add … --transport stdio --scope user tramoya -- "…tramoya-mcp.exe"`) y
comprueba con `claude mcp list`. [Documentación oficial](https://code.claude.com/docs/en/mcp).

### Codex, con tu cuenta de ChatGPT

Codex admite servidores MCP locales e inicia sesión con la cuenta de ChatGPT, sin clave de API. Pega el bloque en
`~/.codex/config.toml` ([ejemplo](../examples/asistentes/codex.config.toml)) y reinícialo. Qué planes lo incluyen lo decide
OpenAI: [documentación oficial](https://learn.chatgpt.com/docs/extend/mcp).

### ChatGPT en el navegador o el móvil

**No puede manejar Tramoya**, y esta versión no lo intenta:

- Solo se conecta a servidores MCP remotos por HTTP. No llega a un programa de tu equipo ni a `localhost`.
- La posibilidad de usar conectores propios que modifiquen cosas está documentada para los planes de empresa y educación.
  Para Plus y Pro no se ha podido confirmar ([ayuda de OpenAI](https://help.openai.com/en/articles/12584461)).
- El túnel seguro que ofrece OpenAI pide una clave de su plataforma de API, justo lo que este proyecto evita
  ([documentación](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels)).

Alternativas: Codex, o pedirle un [JSON de escenas](escenas-json.md) y pegarlo. Qué haría falta para una conexión remota
propia está en [acceso-remoto.md](acceso-remoto.md).

### Otros clientes

Cualquiera que admita servidores MCP por stdio: orden `tramoya-mcp`, sin argumentos, y la variable `TRAMOYA_TOKEN`. Si se
puede ajustar, pon un límite de espera de 60 segundos o más.

## Qué puede pedirse

| Tú dices | El asistente usa |
|---|---|
| «Crea una escena para programar con la pantalla y mi cámara abajo a la derecha» | `create_scene`, `add_source` dos veces. Con dos monitores, te pregunta cuál |
| «Duplica esta escena y prepara una versión vertical» | `duplicate_scene` con `canvas: "vertical"` |
| «Quiero emitir en horizontal y en vertical a la vez» | `set_vertical_canvas`. Tú eliges en Ajustes › Emisión qué destino recibe cada uno |
| «Baja el micrófono un poco y silencia el audio del escritorio» | `set_audio_level` con `change_db: -6`, `set_audio_mute` |
| «Comprueba si está todo preparado para grabar» | `validate_setup` |
| «Prepara el directo y enséñame una vista previa antes de emitir» | `validate_setup`, `capture_preview`, y `start_streaming` solo cuando digas que sí |
| «Emite en Twitch y en YouTube» | `start_streaming` con los dos destinos. Tramoya te los enseña y confirmas una vez |
| «Corta solo YouTube» | `stop_streaming` con ese destino; los demás siguen |
| «Pon encima esta página de alertas: https://…» | `add_source` de tipo web. Tramoya te enseña la dirección y la aceptas tú |
| «Pon un rótulo con mi nombre en el tercio inferior» | `add_source` de tipo texto con `placement: "lower_third"` |
| «Graba esto como “Clase 3”» | `start_recording` con ese nombre |
| «Graba 30 segundos» | `start_recording` con `seconds: 30`; Tramoya se detiene sola |
| «Deshaz lo último» | `undo` |

### Herramientas

- **Consultar**: `get_capabilities`, `get_status`, `list_scenes`, `list_sources`, `list_devices`, `validate_setup`,
  `check_confirmation`.
- **Vista previa**: `capture_preview`.
- **Editar**: `create_scene`, `duplicate_scene`, `set_active_scene`, `set_vertical_canvas`, `delete_scene`, `add_source`,
  `update_source`, `update_source_transform`, `set_source_visibility`, `remove_source`, `reload_page`, `set_audio_level`, `set_audio_mute`,
  `undo`.
- **Grabar**: `start_recording`, `stop_recording`.
- **Emitir**: `start_streaming`, `stop_streaming`.

Recursos: `tramoya://guia`, `tramoya://estado`, `tramoya://escenas` y `tramoya://formato-escenas`.

Los errores llevan un código, una explicación y qué hacer. `ambiguous` incluye las opciones para que elijas tú.

## Lo que controlas tú

- **Permisos por asistente**: consultar, editar, grabar, emitir y recibir la vista previa sin preguntar. De entrada, solo
  los dos primeros.
- **Preguntas en la aplicación** antes de emitir (siempre), eliminar una escena o una fuente, abrir una página web nueva, usar
  una imagen de fuera de tu carpeta de imágenes o enviar una vista previa. «Emitir ahora» solo responde a un clic, para que no se acepte al escribir.
- **Los destinos que aceptas son los que has leído**: si después se marca otro, no entra en esa emisión.
- **Con un directo en marcha**, editar exige también el permiso de emitir: lo que cambie se verá en público.
- **Revocar** un acceso o **apagar** el control por asistentes tiene efecto en la siguiente orden.
- **Registro** de quién hizo qué y cuándo, sin claves ni textos de tus escenas.

El asistente no ve nunca las claves de emisión ni la dirección completa de tus páginas web, no puede cambiar permisos, carpetas ni destinos, y no tiene ninguna
herramienta para ejecutar programas o leer archivos.

Los nombres de ventanas, los textos, las páginas web y la vista previa pueden contener frases que intenten dar órdenes al asistente. Tramoya
se lo advierte, pero el asistente podría equivocarse: por eso lo que tiene consecuencias se confirma en la aplicación.

## Si no funciona

| Qué ves | Qué hacer |
|---|---|
| `assistant_access_off` | Abre Tramoya y activa «Permitir que los asistentes controlen Tramoya» |
| `unauthorized` | El código se revocó o está mal copiado. Crea otro acceso |
| `permission_denied` | Concédelo en Asistentes › Conectados |
| `pending_confirmation` | Hay una pregunta esperando en la ventana de Tramoya |
| El asistente no muestra las herramientas | Reinícialo del todo. Claude Desktop guarda el motivo en `mcp-server-tramoya.log` |
| El instalador dice que está en uso | Cierra también el asistente: mantiene abierto `tramoya-mcp` |
