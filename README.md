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
- `llaves/` guarda la llave que firma la APK y no está en git. Sin ella no se puede actualizar la aplicación instalada.
- Para repartir el programa de Mac sin avisos de seguridad hace falta una cuenta de desarrollador de Apple: se firma con
  `IDENTIDAD` y se notariza.
- Fuera de Windows, la revocación se comprueba con las listas (CRL) que indica cada certificado, no con OCSP.
