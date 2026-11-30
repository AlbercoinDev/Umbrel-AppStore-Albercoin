# Afinado de 0.1.0 · compilación tor-check-6

La versión del manifiesto sigue siendo **0.1.0**. Esta compilación tiene su
propia etiqueta y digest; las instalaciones existentes siguen fijadas por el
digest anterior hasta que se actualicen.

## Cambios

- El CLI de diagnóstico pasa de la imagen `1.0.10` (SimpleX 7.1.4) a la imagen
  `1.0.11` (SimpleX **7.1.5**), la release que acompaña al informe de la
  auditoría de seguridad de Trail of Bits.
- La base del panel pasa a **Python 3.15.2 slim sobre Debian 13**.
- Se mantiene `smp-server v7.1.0` copiado de la imagen oficial, el panel, la
  prueba onion con Tor independiente, la verificación TLS, el estado en vivo y
  la recuperación de procesos.
- No se regeneran identidades, certificados, contraseña SMP ni colas.

## Actualizar sin borrar datos

Como la versión del manifiesto no cambia, Umbrel puede no mostrar un botón de
actualización. Espera a que sincronice la tienda y, si tu umbrelOS incluye el
CLI, usa:

```sh
sudo umbreld client apps.update.mutate --appId albercoin-store-simplex-server
```

No desinstales la app ni uses una reinstalación que borre el directorio de
datos. Conserva una copia offline antes de actualizar una app preliminar.

## Verificar

1. El encabezado del panel debe mostrar **compilación tor-check-6**.
2. La dirección onion, la huella TLS y la contraseña SMP deben seguir siendo las
   mismas.
3. Pulsa **Comprobar servidor por Tor** y revisa las cinco fases. La prueba
   puede tardar varios minutos y no demuestra disponibilidad indefinida.

## Publicación

- Imagen: `ghcr.io/albercoindev/simplex-server:0.1.0-tor-check-6`.
- Digest del índice multiarch: `sha256:79d16f17acc83e74c2368c07f1361e7fc00f123dcab7b708518f8701cbd9395f`.
- Pruebas del workflow: unitarias, smoke SMP/Tor, instalación inicial y
  actualización conservando datos.
