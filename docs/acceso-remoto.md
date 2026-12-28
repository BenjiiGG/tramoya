# Acceso remoto por MCP Streamable HTTP

**No está implementado y nada lo activa.** Tramoya no abre puertos. Esto es el diseño para cuando haga falta un cliente que
no se ejecute en el mismo equipo, como ChatGPT en el navegador.

## Qué cambiaría

`tramoya-mcp` tendría un segundo transporte con las mismas herramientas. Permisos, confirmaciones y registro no cambian,
porque están en la aplicación. Sería un programa aparte que se arranca a mano, con una versión ya elegida de la
[especificación](https://modelcontextprotocol.io/specification/latest).

```text
 cliente remoto ──HTTPS──► proxy o túnel con TLS ──► 127.0.0.1:PUERTO (tramoya-mcp) ──► Tramoya
```

## Requisitos antes de habilitarlo

**Red**
- Escuchar solo en `127.0.0.1`. La exposición la hace un túnel o un proxy que la persona configura a propósito.
- Comprobar `Origin` y `Host` en cada petición, para que una web abierta en el navegador no pueda llegar al servidor local.
- TLS obligatorio fuera del equipo. Nunca HTTP en claro, tampoco en la red de casa.

**Autenticación**
- El código fijo de stdio no sirve: OAuth 2.1 con PKCE, como pide la especificación para HTTP.
- Metadatos del recurso protegido (RFC 9728) y códigos emitidos para este servidor concreto (RFC 8707). Rechazar los que
  sean para otro, y no reenviarlos nunca.
- Códigos de vida corta, revocables desde la pantalla Asistentes, y límite de peticiones.

**Permisos más estrictos que en local**
- De entrada, solo consultar. Emitir y la vista previa se conceden aparte y se confirman siempre en la aplicación.
- Aviso permanente en la ventana mientras esté activo, y apagado automático al cerrar o tras un tiempo sin uso.

**Privacidad**
- Los títulos de ventana y la vista previa saldrían del equipo y pasarían por el proveedor del túnel y el del asistente.

## Costes

| Opción | Coste | Inconvenientes |
|---|---|---|
| Túnel de un proveedor | Suele haber uno gratuito; un nombre fijo puede ser de pago | Dependes de él y ve el tráfico si termina el TLS |
| Servidor propio con proxy | El servidor y el dominio | Hay que mantenerlo al día |
| Túnel MCP de OpenAI | Exige una clave de su plataforma de API | Contradice el objetivo de este proyecto |

No hay coste por uso de modelos en ninguno de los casos: el asistente es quien razona, con tu suscripción.

## Qué falta por confirmar

Si tu cuenta de ChatGPT permite conectores propios con acciones de escritura. Hoy está documentado para los planes de
empresa y educación. Conviene comprobarlo en la cuenta antes de escribir una línea.
