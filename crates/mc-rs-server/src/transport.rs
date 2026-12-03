//! Façade de transport : RakNet aujourd'hui, NetherNet à côté.
//!
//! Tout envoi vers un client passe déjà par `send_to_session`. Cette façade est
//! donc le point unique où le transport réel est choisi : RakNet pour les
//! clients <= 1.26.51, NetherNet pour les clients >= 1.26.60 (voir
//! `dev-docs/39-NETHERNET-INTEGRATION.md`).
//!
//! La façade délègue le reste (`accept`, `tick_sessions`, `recv_and_process`,
//! `session_count`) à RakNet via `Deref`, pour ne pas réécrire 4 000 lignes.

use std::net::SocketAddr;
use std::ops::{Deref, DerefMut};

use mc_rs_raknet::protocol::datagram::Reliability;
use mc_rs_raknet::RakNetServer;

/// Transport qui porte un pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    /// Client <= 1.26.51, session RakNet sur UDP.
    RakNet,
    /// Client >= 1.26.60, session NetherNet (WebRTC) sur TCP 19132.
    NetherNet,
}

/// Transport d'envoi unique du serveur.
pub struct Transport {
    raknet: RakNetServer,
}

impl Transport {
    /// Enveloppe un serveur RakNet déjà lié.
    pub fn new(raknet: RakNetServer) -> Self {
        Self { raknet }
    }

    /// Envoie un batch déjà encodé (`0xFE || charge`) à une session.
    ///
    /// `payload` est exactement ce que produit `Connection::prepare_for_send`.
    pub fn send_to_session(
        &mut self,
        addr: &SocketAddr,
        payload: Vec<u8>,
        reliability: Reliability,
        immediate: bool,
    ) {
        self.raknet
            .send_to_session(addr, payload, reliability, immediate);
    }

    /// Transport d'où vient `addr`.
    ///
    /// NetherNet n'est pas encore branché : tous les pairs sont RakNet, donc
    /// cette fonction renvoie toujours [`TransportKind::RakNet`] aujourd'hui.
    /// Elle prend déjà l'adresse pour que les appelants (logs, statistiques)
    /// n'aient pas à changer quand la carte des pairs NetherNet existera.
    pub fn kind(&self, _addr: &SocketAddr) -> TransportKind {
        TransportKind::RakNet
    }
}

impl Deref for Transport {
    type Target = RakNetServer;

    fn deref(&self) -> &RakNetServer {
        &self.raknet
    }
}

impl DerefMut for Transport {
    fn deref_mut(&mut self) -> &mut RakNetServer {
        &mut self.raknet
    }
}
