//! Firma el aviso de una versión para que los programas instalados se actualicen.
//!
//! `firmar_version <llave.pk8> <llave pública> [<versión> <instalador.msi> <actualizacion.txt>]`. La primera vez crea la
//! llave; sin ella no se puede publicar ninguna actualización más.

use std::path::Path;
use std::{env, fs};

use ring::digest::{SHA256, digest};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair as _};

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let [key, public, rest @ ..] = args.as_slice() else { panic!("faltan las rutas de la llave") };
    if !Path::new(key).exists() {
        let new = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("hay números al azar");
        fs::write(key, new.as_ref()).expect("se guarda la llave");
        println!("Llave nueva en {key}: guarda una copia.");
    }
    let pair = Ed25519KeyPair::from_pkcs8(&fs::read(key).expect("se lee la llave")).expect("la llave es válida");
    let own = pair.public_key().as_ref();
    if !Path::new(public).exists() {
        fs::write(public, own).expect("se guarda la llave pública");
    }
    assert_eq!(fs::read(public).expect("se lee la llave pública"), own, "el programa lleva otra llave pública");
    let [version, installer, notice] = rest else { return };
    let hash = hex(digest(&SHA256, &fs::read(installer).expect("se lee el instalador")).as_ref());
    let text = format!("{version}\n{hash}\n");
    fs::write(notice, format!("{}\n{text}", hex(pair.sign(text.as_bytes()).as_ref()))).expect("se guarda el aviso");
    println!("{notice}: versión {version}");
}
