# LocalSend Web para Umbrel

Cliente web **no oficial** para [LocalSend](https://localsend.org), pensado para
tu Umbrel. Habla el protocolo LocalSend v2.2 sobre HTTPS, se anuncia por
multicast y permite enviar y recibir ficheros y mensajes de texto desde el
navegador con la app oficial de LocalSend en móvil, tablet o escritorio.

> **Estado: preview 0.1.3.** Es una primera versión para probar. No sustituye a
> la app oficial y algunas funciones todavía no están implementadas.

## Qué incluye

- **Recepción LocalSend** con descubrimiento multicast y PIN opcional.
- **Quick Save**: aceptar todo, aceptar solo dispositivos conocidos o preguntar
  en la interfaz.
- **Envío desde el navegador**: selecciona ficheros o escribe un mensaje,
  elige un dispositivo y envía. También puedes añadir un dispositivo a mano por
  IP y puerto (Tailscale o redes sin multicast).
- **Mensajes de texto**: se muestran inline, como en la app oficial. Los
  mensajes de más de 16 KB se envían como fichero `.txt`.
- **PIN de envío** opcional para receptores protegidos.
- **Ficheros recibidos** en la carpeta interna de la app (`/data/received`) por
  defecto. Puedes cambiarla en Ajustes a otra subcarpeta de los datos de la app
  o de Descargas de Umbrel.
- **Historial** de envíos y recepciones con borrado manual y limpieza
  automática configurable (1, 7, 30 días o nunca).
- **Alias automático** basado en el nombre de la máquina y un sufijo aleatorio,
  editable en Ajustes.
- **Ajustes** de alias, PIN de recepción, PIN de envío, Quick Save, carpeta de
  recepción e historial.

## Instalación

1. Añade la tienda `https://github.com/AlbercoinDev/Umbrel-AppStore-Albercoin`
   en **Ajustes → App Store → Custom App Repositories**.
2. Instala **LocalSend Web**.
3. Abre la app desde Umbrel. La primera vez verás la pantalla **Enviar**.

No hace falta mantener la pestaña abierta: el receptor y el descubrimiento
siguen funcionando en segundo plano mientras la app esté instalada y arrancada
en Umbrel.

## Primeros pasos

1. En **Ajustes**, revisa el alias (por ejemplo `umbrel-home-7k2f`) y,
   opcionalmente, un PIN para recibir. Guardar el alias o el PIN reinicia el
   receptor unos segundos.
2. En el móvil, abre LocalSend: el Umbrel aparecerá como un dispositivo más en
   la red. Envía un fichero o un mensaje.
3. Los ficheros aparecen en **Recibir** y en **Ficheros**. Los mensajes se
   muestran inline y se pueden copiar.
4. Para enviar desde el Umbrel, elige un fichero o escribe un mensaje en
   **Enviar**, selecciona el dispositivo y pulsa el botón correspondiente.
5. Revisa la **carpeta de recepción** en Ajustes. Por defecto es
   `/data/received` (dentro de los datos de la app). Los ficheros que ya
   estuvieran en `Downloads/LocalSend` no se mueven.

## Puertos y red

- **2195/tcp**: interfaz web (publicada por Umbrel con login).
- **53317/tcp**: protocolo LocalSend. Es el puerto por defecto de la app; debe
  estar libre en el host.
- **2196/tcp**: API interna del panel. Está protegida por un token que solo usa
  el contenedor web. No se publica en la `.onion`.
- El contenedor del receptor usa **red host** porque el descubrimiento
  multicast no funciona en la red bridge de Docker.

## Tailscale

- Funciona por **IP del tailnet**: en LocalSend, añade un favorito con la IP
  `100.x.y.z` y el puerto `53317`.
- **No hay descubrimiento automático** sobre Tailscale: el tailnet no transporta
  multicast. Es una limitación de LocalSend, no de esta app.
- El panel es accesible por la IP de Tailscale en el puerto 2195, con el login
  de Umbrel.

## Tor

- El panel es accesible por la `.onion` de la app si tienes activado el acceso
  remoto por Tor en Umbrel (siempre con login).
- **Las transferencias LocalSend no funcionan por Tor**: el protocolo no soporta
  SOCKS ni `.onion`, y el descubrimiento es multicast. No expongas el puerto
  53317 por Tor.

## Datos y copias de seguridad

- Identidad, ajustes y token en `${APP_DATA_DIR}/data` (se incluyen en la copia
  de seguridad de la app).
- Ficheros recibidos por defecto en `${APP_DATA_DIR}/data/received` (también
  incluidos en la copia de la app).
- Si eliges una carpeta dentro de `Downloads`, los ficheros van a
  `${UMBREL_ROOT}/data/storage/downloads/...` y no se incluyen en la copia de
  la app.
- Los ficheros antiguos de `Downloads/LocalSend` permanecen donde están; no se
  migran ni se borran.
- Al desinstalar se borra el directorio de datos de la app, incluidos los
  ficheros de `data/received`.

## Desarrollo

```sh
cd backend
cargo build --release
DATA_DIR=/tmp/lsw \
  LOCALSEND_DESTINATION=/tmp/lsw/files \
  API_PORT=2196 LOCALSEND_DISCOVERY=off \
  LOCALSEND_API_TOKEN= \
  STATIC_DIR=../frontend \
  ./target/release/localsend-web
```

Abre `http://127.0.0.1:2196/`. Con `LOCALSEND_API_TOKEN=` vacío la API no pide
token (solo para desarrollo local).

Pruebas de protocolo sin móvil: usa el CLI oficial de LocalSend 1.19 con
`--port 53318`, `send --to 127.0.0.1` para ficheros y
`send --text "hola" --to 127.0.0.1` para mensajes.

## Licencia y atribución

- Backend: código propio bajo **Apache-2.0**, usando el core oficial de
  [localsend/localsend](https://github.com/localsend/localsend) (Apache-2.0) y
  lógica de `serve` adaptada del proyecto oficial.
- Interfaz: diseño propio inspirado en la web oficial de LocalSend; logo de
  LocalSend (Apache-2.0, © Tien Do Nam).
- Este proyecto **no es oficial** y no está afiliado a LocalSend.
