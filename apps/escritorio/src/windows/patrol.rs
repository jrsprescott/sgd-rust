//! Qué hacer con cada TramiteDoc que no funciona. Los que funcionan no se tocan, sean cuantos sean: hay quien trabaja
//! con dos cuentas a la vez.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::health;
use crate::instances::{self, Process};
use crate::theme::Tone;

/// Cuánto puede estar sin conexión. Antes de eso, los de este programa se recuperan solos.
const PATIENCE: Duration = Duration::from_secs(if cfg!(feature = "pruebas") { 15 } else { 60 });
/// Cuánto puede tardar en terminar el que ya recibió el aviso. Pasado ese tiempo, está colgado.
const FAREWELL: Duration = Duration::from_secs(90);
/// Veces que se abre de nuevo la misma cuenta en [`WINDOW`]. Más no arreglaría nada.
const TRIES: usize = 3;
const WINDOW: Duration = Duration::from_secs(1800);

/// Cómo está un TramiteDoc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Condition {
    Good,
    Offline,
    /// Los documentos no le llegan.
    Failing,
    /// Ya le pidieron terminar.
    Closing,
    /// El programa original, sin conexión.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Renew,
    Kill,
    /// Se agotaron los intentos.
    GiveUp,
}

/// Lo que se recuerda de un TramiteDoc entre una vuelta y otra.
struct Record {
    condition: Condition,
    since: Instant,
    /// Cuándo se abrió de nuevo esta cuenta, también en los procesos anteriores.
    renewals: Vec<Instant>,
    has_given_up: bool,
}

/// Lo que se sabe de cada TramiteDoc abierto, por su número de proceso.
#[derive(Default)]
pub struct Patrol(HashMap<u32, Record>);

impl Patrol {
    /// Revisa todos y atiende a los que no funcionan. Devuelve qué contarle al usuario.
    pub fn round(&mut self) -> Option<(String, Tone)> {
        let (own, original) = (instances::current(), instances::original());
        // Sin originales abiertos no hace falta mirar las conexiones; si Windows no las dice, no se cierra nada.
        let connected = if original.is_empty() { None } else { instances::connected() };
        let own = own.iter().map(|p| (p, own_condition(p)));
        let original = original.iter().map(|p| {
            let is_lost = connected.as_ref().is_some_and(|c| !c.contains(&p.pid()));
            (p, if is_lost { Condition::Lost } else { Condition::Good })
        });
        let all: Vec<(&Process, Condition)> = own.chain(original).collect();
        let seen: Vec<_> = all.iter().map(|(p, condition)| (p.pid(), p.parent(), *condition)).collect();
        let mut notice = None;
        for (pid, action) in self.decide(&seen, Instant::now()) {
            let Some((process, condition)) = all.iter().find(|(p, _)| p.pid() == pid) else { continue };
            let what =
                if *condition == Condition::Failing { "no cargaba los documentos" } else { "perdió la conexión" };
            let (text, tone) = match action {
                Action::Renew => {
                    process.ask_renew();
                    (format!("TramiteDoc {what}: se abrió de nuevo."), Tone::Good)
                }
                Action::Kill => {
                    process.kill();
                    if *condition == Condition::Closing {
                        health::log("TramiteDoc: se cerró uno que no respondía.");
                        continue;
                    }
                    let text = "TramiteDoc perdió la conexión y se cerró. Actualiza la página del SGD para abrirlo.";
                    (text.into(), Tone::Warning)
                }
                Action::GiveUp => {
                    let text = format!("TramiteDoc {what} y no se pudo restablecer. Vuelve a ingresar al SGD.");
                    (text, Tone::Warning)
                }
            };
            health::log(&text);
            notice = Some((text, tone));
        }
        notice
    }

    /// Qué hacer con cada uno, dados su número de proceso, el de quien lo abrió y cómo está.
    fn decide(&mut self, seen: &[(u32, u32, Condition)], now: Instant) -> Vec<(u32, Action)> {
        let mut records = HashMap::new();
        let mut actions = Vec::new();
        for &(pid, parent, condition) in seen {
            let mut record = match self.0.remove(&pid) {
                Some(old) if old.condition == condition => old,
                Some(old) => Record { condition, since: now, ..old },
                None => {
                    // El relevo lo abre el averiado, y hereda su cuenta de intentos. El anterior puede seguir abierto.
                    let before = self.0.get(&parent).or_else(|| records.get(&parent));
                    let renewals = before.map(|r: &Record| r.renewals.clone()).unwrap_or_default();
                    Record { condition, since: now, renewals, has_given_up: false }
                }
            };
            let time = now.duration_since(record.since);
            record.renewals.retain(|&at| now.duration_since(at) < WINDOW);
            let is_due = match condition {
                Condition::Good => {
                    record.has_given_up = false;
                    false
                }
                Condition::Failing => true,
                Condition::Offline | Condition::Lost => time >= PATIENCE,
                Condition::Closing => time >= FAREWELL,
            };
            if is_due {
                let action = match condition {
                    Condition::Closing | Condition::Lost => Some(Action::Kill),
                    // Recién avisado: el relevo está por aparecer.
                    _ if record.renewals.last().is_some_and(|&at| now.duration_since(at) < PATIENCE) => None,
                    _ if record.renewals.len() < TRIES => {
                        record.renewals.push(now);
                        Some(Action::Renew)
                    }
                    _ if record.has_given_up => None,
                    _ => {
                        record.has_given_up = true;
                        Some(Action::GiveUp)
                    }
                };
                actions.extend(action.map(|a| (pid, a)));
            }
            records.insert(pid, record);
        }
        self.0 = records;
        actions
    }
}

fn own_condition(process: &Process) -> Condition {
    if process.is_closing() {
        Condition::Closing
    } else if process.is_failing() {
        Condition::Failing
    } else if process.is_online() {
        Condition::Good
    } else {
        Condition::Offline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_secs(5);

    #[test]
    fn leaves_working_sessions_alone() {
        let (mut patrol, start) = (Patrol::default(), Instant::now());
        for turn in 0..1000 {
            let seen = [(1, 0, Condition::Good), (2, 0, Condition::Good), (3, 0, Condition::Good)];
            assert!(patrol.decide(&seen, start + STEP * turn).is_empty());
        }
    }

    #[test]
    fn renews_only_the_broken_one() {
        let (mut patrol, start) = (Patrol::default(), Instant::now());
        let seen = [(1, 0, Condition::Good), (2, 0, Condition::Offline)];
        assert!(patrol.decide(&seen, start).is_empty(), "primero se recupera solo");
        assert_eq!(patrol.decide(&seen, start + PATIENCE), [(2, Action::Renew)]);
        assert!(patrol.decide(&seen, start + PATIENCE + STEP).is_empty(), "se espera al relevo");
        let failing = [(1, 0, Condition::Failing)];
        assert_eq!(Patrol::default().decide(&failing, start), [(1, Action::Renew)]);
    }

    #[test]
    fn gives_up_after_a_few_tries() {
        let (mut patrol, mut now) = (Patrol::default(), Instant::now());
        // Cada relevo falla igual que el anterior, que todavía se está cerrando.
        let mut actions = Vec::new();
        for pid in 1..=6 {
            let seen = [(pid, pid - 1, Condition::Failing), (pid - 1, 0, Condition::Closing)];
            actions.extend(patrol.decide(&seen, now).into_iter().map(|(_, action)| action));
            now += PATIENCE;
        }
        assert_eq!(actions[..4], [Action::Renew, Action::Renew, Action::Renew, Action::GiveUp]);
        assert!(!actions[4..].contains(&Action::Renew));
        let seen = [(6, 5, Condition::Failing)];
        assert_eq!(patrol.decide(&seen, now + WINDOW), [(6, Action::Renew)], "más tarde se vuelve a intentar");
    }

    #[test]
    fn closes_what_cannot_be_renewed() {
        let (mut patrol, start) = (Patrol::default(), Instant::now());
        let seen = [(1, 0, Condition::Lost), (2, 0, Condition::Good), (3, 0, Condition::Closing)];
        assert!(patrol.decide(&seen, start).is_empty());
        assert_eq!(patrol.decide(&seen, start + FAREWELL), [(1, Action::Kill), (3, Action::Kill)]);
        // Si la conexión vuelve, el tiempo empieza de cero.
        let mut patrol = Patrol::default();
        patrol.decide(&[(1, 0, Condition::Lost)], start);
        patrol.decide(&[(1, 0, Condition::Good)], start + STEP);
        assert!(patrol.decide(&[(1, 0, Condition::Lost)], start + PATIENCE).is_empty());
    }
}
