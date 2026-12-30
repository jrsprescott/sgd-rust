# Complementos del SGD en Rust

TramiteDoc, la firma digital y la lista de confianza (TSL) en un solo programa para Windows y Mac, y una aplicación de
Android para ver y cargar documentos.

| Entrega | Qué hace | Cómo se crea |
| --- | --- | --- |
| `dist/SGD-Firma-<versión>-x64.msi` | Windows: TramiteDoc, firma y TSL en un ejecutable | `apps/escritorio/instalador/crear.sh` |
| `dist/SGD-Firma-<versión>.dmg` | Mac (Intel y Apple Silicon): lo mismo que en Windows | `apps/escritorio/instalador/mac/crear.sh` en una Mac, o el flujo «Mac» de GitHub |
| `dist/SGD-Movil-<versión>.apk` | Android 8 o posterior: la web del SGD con TramiteDoc dentro, sin firma; los documentos quedan en Descargas/TDocumentos | `apps/android/crear.sh` |

## Partes

- `crates/sgd-core`: el protocolo de TramiteDoc, común a todos. Interpreta el enlace `Tramitedoc:`, se conecta al SGD,
  descarga, carga y dice dónde debe quedar cada documento firmado.
- `apps/escritorio`: el programa de Windows y Mac. En `src/windows` está lo que hace Windows (certificados, firma,
  tarjetas) y en `src/portatil`, lo que hace falta en los demás sistemas.
- `apps/android`: la aplicación, con su parte en Rust en `nucleo`.

## Cómo funciona el programa de escritorio

- Sin argumentos es la ventana de firma.
- Con un enlace `Tramitedoc:` no muestra ventana: atiende a la web hasta que se cierra la sesión. Solo acepta
  servidores `.gob.pe` con conexión cifrada y certificado válido.
- Cuando la web pide una firma, se abre a sí mismo con `--firmar <tipo>:<documento>…` y guarda el resultado con el
  nombre que el SGD espera (`[NF]`, `[VF]`, `[AF]`, `[RF]` o `[F]`). Si el nombre del documento lo pide, estampa la
  fecha y el número, con las medidas de FirmaONPE.

En una Mac los certificados salen del Llavero y de los controladores PKCS#11 instalados (DNI electrónico, tokens). Si un
controlador no se encuentra solo, la variable `SGD_PKCS11` indica su ruta.

## El vigilante (Windows)

`SGD.exe --vigilante` empieza con Windows y pone un icono junto al reloj. Cada 5 segundos revisa, y restablece solo:

- La lista de confianza (TSL) de este programa, y la de FirmaONPE en `~/.FirmaONPE/cache`. Cada 12
  horas descarga la vigente; sin Internet repone la que vino con el programa.
- El certificado del token o del DNI. Desde octubre de 2025 Windows lo enlaza con un controlador que FirmaONPE no admite
  («tipo de proveedor no válido», KB5073121); se vuelve a enlazar con el anterior, sin pedir el PIN.
- El enlace `Tramitedoc:`, si otro programa lo tomó. Solo en la versión instalada.
- Los TramiteDoc. Puede haber varios, uno por cada cuenta con la que se entró al SGD; de la misma sesión queda solo el
  más reciente. El que lleva un minuto sin conexión, o al que no le cargan los documentos (dos seguidos, o uno detenido
  dos minutos y medio), se abre de nuevo con la misma cuenta, hasta 3 veces en media hora. El original que perdió la
  conexión se cierra, porque no sabe recuperarla: hay que actualizar la página del SGD.

Con un clic o doble clic en el icono se abre, abajo a la derecha, una ventana (`src/windows/panel.rs`) para restablecer lo
que se marque, abrir el SGD y copiar los datos del equipo. Los logos son `recursos/iconos/bandeja.png` (icono) y
`panel.png` (esa ventana); la ventana de firma conserva los suyos.

El botón «Estado» de la ventana muestra lo mismo y permite restablecer todo. Lo reparado queda en
`%LOCALAPPDATA%\SGD\vigilante.log`. `SGD.exe --cerrar` termina el vigilante y los TramiteDoc; lo usa el instalador.

## Probar

```sh
cargo test --workspace
# El motor de Mac, en Windows:
cargo test -p sgd-escritorio --features portatil
# Un SGD simulado en http://127.0.0.1:8281/, para programas compilados con la característica `pruebas`:
cargo run -p sgd-core --features pruebas --example sgd_simulado -- apps/escritorio/tests/fixtures/basico.pdf
```

Con `pruebas`, `SGD_DOCUMENTOS` cambia la carpeta de documentos. En las versiones de depuración, `FIRMAPERU_PFX` indica
un certificado de prueba. Nada de esto existe en lo que se entrega.

## Hay que saber

- El MSI pasa a atender los enlaces `Tramitedoc:` en lugar del TramiteDoc original. Al desinstalarlo hay que reinstalar
  el original para volver a usarlo.
- El programa instalado busca versiones nuevas en las publicaciones de GitHub. Para publicar una: `crear.sh`, después
  `cargo run -p sgd-escritorio --example firmar_version -- llaves/actualizacion.pk8
  apps/escritorio/recursos/actualizacion.pub <versión> <msi> dist/actualizacion.txt`, y subir el MSI y
  `actualizacion.txt` a la publicación `v<versión>`. Solo se instala lo firmado con `llaves/actualizacion.pk8`.
- `llaves/` guarda esa llave y la que firma la APK, y no está en git. Sin ella no se puede actualizar la aplicación instalada.
- Para repartir el programa de Mac sin avisos de seguridad hace falta una cuenta de desarrollador de Apple: se firma con
  `IDENTIDAD` y se notariza.
- Fuera de Windows, la revocación se comprueba con las listas (CRL) que indica cada certificado, no con OCSP.
