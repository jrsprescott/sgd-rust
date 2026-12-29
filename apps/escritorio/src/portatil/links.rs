//! Enlaces `Tramitedoc:` en una Mac: el sistema no los pasa como argumento, sino como un aviso al programa.

use std::cell::Cell;
use std::process::{self, Command};

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplicationDidFinishLaunchingNotification, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter};

use crate::session::is_link;

/// `GURL`: clase y número del aviso de abrir una dirección.
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
/// `----`: el dato principal de un aviso.
const DIRECT: u32 = u32::from_be_bytes(*b"----");

struct State {
    is_open: Cell<bool>,
}

define_class!(
    // SAFETY: `NSObject` no exige nada a sus derivadas, y esta no implementa `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SGDLinks"]
    #[ivars = State]
    struct Links;

    impl Links {
        #[unsafe(method(willLaunch:))]
        fn will_launch(&self, _: &NSNotification) {
            let manager = NSAppleEventManager::sharedAppleEventManager();
            // SAFETY: `receive:reply:` existe y recibe los dos descriptores que manda el sistema.
            unsafe {
                let _: () = msg_send![
                    &manager,
                    setEventHandler: self,
                    andSelector: sel!(receive:reply:),
                    forEventClass: GET_URL,
                    andEventID: GET_URL
                ];
            }
        }

        #[unsafe(method(didLaunch:))]
        fn did_launch(&self, _: &NSNotification) {
            self.ivars().is_open.set(true);
        }

        #[unsafe(method(receive:reply:))]
        fn receive(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
            // SAFETY: recibe un código de cuatro letras y devuelve un descriptor o nada.
            let address: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT] };
            let link = address.and_then(|d| d.stringValue()).map(|s| s.to_string());
            let Some(link) = link.filter(|l| is_link(l)) else { return };
            // La sesión va en otro proceso, sin ventana: esta puede cerrarse sin cortarla.
            let started = std::env::current_exe().and_then(|exe| Command::new(exe).arg(link).spawn());
            if let Err(e) = started {
                crate::dialogs::alert(&format!("No se pudo iniciar TramiteDoc: {e}"));
            }
            if !self.ivars().is_open.get() {
                // Solo se abrió por el enlace: no hace falta ninguna ventana.
                process::exit(0);
            }
        }
    }
);

/// Empieza a atender los enlaces. Hay que guardar lo que devuelve mientras el programa esté abierto.
pub fn listen() -> Option<Retained<impl Sized>> {
    let thread = MainThreadMarker::new()?;
    let links = Links::alloc(thread).set_ivars(State { is_open: Cell::new(false) });
    // SAFETY: es el `init` de `NSObject`.
    let links: Retained<Links> = unsafe { msg_send![super(links), init] };
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: los métodos existen y reciben una notificación; quien llama conserva el objeto.
    unsafe {
        center.addObserver_selector_name_object(
            &links,
            sel!(willLaunch:),
            Some(NSApplicationWillFinishLaunchingNotification),
            None,
        );
        center.addObserver_selector_name_object(
            &links,
            sel!(didLaunch:),
            Some(NSApplicationDidFinishLaunchingNotification),
            None,
        );
    }
    Some(links)
}
