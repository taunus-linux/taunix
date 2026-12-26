//! The passphrase questions of iwd.
use crate::handle::PasswordSlot;
use crate::objects::{props, text};
use crate::{Attempts, Event, Objects};
use std::sync::{Arc, Mutex};
use zbus::zvariant::OwnedObjectPath;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "net.connman.iwd.Agent.Error")]
pub(crate) enum IwdAgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Canceled(String),
}

/// iwd's agent: passphrases are asked from the user.
pub(crate) struct IwdAgent {
    pub pending: PasswordSlot,
    /// the last read of iwd (network names)
    pub names: Arc<Mutex<Objects>>,
    pub attempts: Arc<Mutex<Attempts>>,
    pub events: Arc<dyn Fn(Event) + Send + Sync>,
}

#[zbus::interface(name = "net.connman.iwd.Agent")]
impl IwdAgent {
    fn release(&self) {}

    async fn request_passphrase(&self, network: OwnedObjectPath) -> Result<String, IwdAgentError> {
        let name = props(&self.names.lock().unwrap(), network.as_str(), "net.connman.iwd.Network")
            .and_then(|n| text(n, "Name"))
            .unwrap_or("network")
            .to_string();
        let (tx, rx) = async_channel::bounded(1);
        *self.pending.lock().unwrap() = Some(tx);
        self.attempts.lock().unwrap().asked(network.as_str());
        (self.events)(Event::AskPassword(Some(name)));
        match rx.recv().await {
            Ok(Some(pw)) => Ok(pw),
            _ => Err(IwdAgentError::Canceled("canceled".into())),
        }
    }

    fn request_private_key_passphrase(
        &self,
        _network: OwnedObjectPath,
    ) -> Result<String, IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }
    fn request_user_name_and_password(
        &self,
        _network: OwnedObjectPath,
    ) -> Result<(String, String), IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }
    fn request_user_password(
        &self,
        _network: OwnedObjectPath,
        _user: String,
    ) -> Result<String, IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }

    fn cancel(&self, _reason: String) {
        if let Some(tx) = self.pending.lock().unwrap().take() {
            let _ = tx.try_send(None);
        }
        (self.events)(Event::AskPassword(None));
    }
}
