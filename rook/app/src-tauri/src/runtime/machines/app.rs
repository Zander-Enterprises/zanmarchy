//! The commands with which the Team page chooses one of the owner's machines
//! and looks at its Ollama. They only pass on, off the main thread.

use std::sync::Arc;

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use super::{Answer, ChosenMachine, Machine, Machines, link, tailnet::Tailnet};
use crate::chat::Chats;
use crate::team::app::{Problem, off_main};

pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-machines")
        .setup(|app, _| {
            let tailnet = Tailnet::new(vec!["tailscale".into()]);
            app.manage(Arc::new(Machines::new(tailnet, link::dial())));
            Ok(())
        })
        .build()
}

/// What the page shows. No other machine is contacted for it.
#[derive(Debug, Serialize)]
pub struct MachinesView {
    machines: Vec<Machine>,
    chosen: Option<ChosenMachine>,
    /// Why there is no list, for the owner.
    problem: Option<String>,
}

fn view(machines: &Machines, chats: &Chats) -> Result<MachinesView, Problem> {
    let chosen = chats.machine().map_err(|error| error.message)?;
    let (machines, problem) = match machines.list() {
        Ok(machines) => (machines, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    Ok(MachinesView {
        machines,
        chosen,
        problem,
    })
}

#[tauri::command]
pub async fn machines_look(
    machines: State<'_, Arc<Machines>>,
    chats: State<'_, Arc<Chats>>,
) -> Result<MachinesView, Problem> {
    let (machines, chats) = (Arc::clone(&machines), Arc::clone(&chats));
    off_main(move || view(&machines, &chats)).await
}

/// Saves the machine `id` as the one Rook may use, or none.
#[tauri::command]
pub async fn machine_choose(
    machines: State<'_, Arc<Machines>>,
    chats: State<'_, Arc<Chats>>,
    id: Option<String>,
) -> Result<MachinesView, Problem> {
    let (machines, chats) = (Arc::clone(&machines), Arc::clone(&chats));
    off_main(move || choose(&machines, &chats, id.as_deref())).await
}

fn choose(machines: &Machines, chats: &Chats, id: Option<&str>) -> Result<MachinesView, Problem> {
    let chosen = id.map(|id| machines.choose(id)).transpose()?;
    let saved = chats.set_machine(chosen.as_ref());
    saved.map_err(|error| error.message)?;
    view(machines, chats)
}

/// Asks the Ollama of the chosen machine. Only the owner's click calls it.
#[tauri::command]
pub async fn machine_ask(
    machines: State<'_, Arc<Machines>>,
    chats: State<'_, Arc<Chats>>,
) -> Result<Answer, Problem> {
    let (machines, chats) = (Arc::clone(&machines), Arc::clone(&chats));
    off_main(move || ask(&machines, &chats)).await
}

fn ask(machines: &Machines, chats: &Chats) -> Result<Answer, Problem> {
    let chosen = chats.machine().map_err(|error| error.message)?;
    let chosen = chosen.ok_or("Choose one of your machines first.")?;
    Ok(machines.ask(&chosen.id)?)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Net;
    use super::*;
    use crate::chat::tests::Room;

    #[test]
    fn only_the_check_contacts_the_chosen_machine() {
        let (net, room) = (Net::new(), Room::new("machine-commands"));
        let (machines, chats) = (&net.machines, &room.chats());
        // Nothing is chosen yet.
        assert!(ask(machines, chats).is_err());
        let seen = view(machines, chats).unwrap();
        assert_eq!((seen.machines.len(), seen.chosen), (1, None));
        assert!(choose(machines, chats, Some("n2")).is_err());
        assert_eq!(chats.machine().unwrap(), None);
        let seen = choose(machines, chats, Some("n1")).unwrap();
        assert_eq!(seen.chosen.unwrap().name, "box");
        assert!(net.dialed().is_empty());

        ask(machines, chats).unwrap();
        assert!(!net.dialed().is_empty());
        let seen = choose(machines, chats, None).unwrap();
        assert_eq!(seen.chosen, None);
        assert!(ask(machines, chats).is_err());
    }
}
