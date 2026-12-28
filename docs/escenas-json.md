# Escenas en JSON

Para preparar escenas sin conector: pide a cualquier asistente que las escriba, cópialas y pégalas en
**Proyecto › Importar o exportar escenas**. La aplicación las valida, enseña cómo quedarían y no cambia nada hasta que lo aplicas.

- Esquema: [schemas/escenas-v1.schema.json](../schemas/escenas-v1.schema.json), generado desde el código.
- Ejemplos: [programar](../examples/escenas/programar.json), [vertical](../examples/escenas/vertical.json) y
  [directo completo](../examples/escenas/directo-completo.json). Las pruebas comprueban que siguen siendo válidos.

```json
{
  "format": "tramoya-scenes",
  "version": 1,
  "scenes": [
    {
      "name": "Programar",
      "sources": [
        { "type": "display", "placement": "full" },
        { "type": "camera", "placement": "bottom_right", "fit": "cover" }
      ]
    }
  ]
}
```

## Reglas

- Las fuentes van de atrás hacia delante: la última tapa a las anteriores.
- `placement` coloca sin calcular píxeles; `transform` da el rectángulo exacto. No se pueden usar los dos.
- `device` es el identificador o parte del nombre. Si falta y hay varios dispositivos, la importación te deja elegir.
- Un campo desconocido es un error, para que una errata no pase inadvertida.

## Qué no puede hacer

No admite órdenes ni claves de emisión, y no puede empezar a grabar ni a emitir. Las páginas web (`"type": "web"`, con `url`
y, si quieres, `page_size`) se importan cerradas: no se conecta a ninguna hasta que la permites. Las imágenes tienen que ser
archivos locales con extensión de imagen; las rutas de red se rechazan. Límites: 1 MB, 50 escenas, 64 fuentes por escena y 6
entradas de audio.

## Al exportar

Las páginas web van con su dirección completa, que puede llevar una clave. Bórrala antes de compartir el archivo.

## Texto para pedírselo a un asistente

> Escribe un JSON con el formato «tramoya-scenes» versión 1 que te adjunto como esquema. Quiero una escena llamada
> «Entrevista», vertical, con mi cámara llenando la mitad de abajo y la pantalla en la de arriba. No inventes nombres de
> dispositivos: omite «device». Responde solo con el JSON.
