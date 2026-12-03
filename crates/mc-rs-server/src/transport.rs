//! Façade de transport : RakNet et NetherNet derrière une seule interface.
//!
//! Tout envoi vers un client passe par `send_to_session`. Cette façade est donc
//! le point unique où le transport réel est choisi : RakNet pour les clients
//! <= 1.26.51, NetherNet pour les clients >= 1.26.60 (voir
//! `dev-docs/39-NETHERNET-INTEGRATION.md`).
//!
//! NetherNet possède sa propre tâche d'acceptation : le serveur HTTP/WebRTC vit
//! hors de la boucle UDP de RakNet. Les pairs acceptés sont remontés par un
//! canal, puis la boucle principale les traite exactement comme des pairs
//! RakNet.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::ops::{Deref, DerefMut};

use mc_rs_nethernet::{Bytes, Peer as NetherPeer, Server as NetherServer};
use mc_rs_raknet::protocol::datagram::Reliability;
use mc_rs_raknet::{RakNetServer, SessionEvent};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Transport qui porte un pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    /// Client <= 1.26.51, session RakNet sur UDP.
    RakNet,
    /// Client >= 1.26.60, session NetherNet (WebRTC) sur TCP 19132.
    NetherNet,
}

/// Pair exposé à la boucle principale, quel que soit le transport.
pub struct TransportPeer {
    /// Adresse qui identifie le pair dans les cartes du serveur.
    pub addr: SocketAddr,
    /// Événements de session, dans le même format que RakNet.
    pub event_rx: mpsc::UnboundedReceiver<SessionEvent>,
    /// Transport d'où vient ce pair.
    pub kind: TransportKind,
}

/// Message sortant d'un pair NetherNet.
enum NetherOut {
    /// Un batch Bedrock complet, sans `0xFE`.
    Batch(Bytes),
    /// Demande de fermeture de la session.
    Close,
}

/// Pair NetherNet accepté, en attente de prise en charge par la boucle.
struct AcceptedNether {
    addr: SocketAddr,
    event_rx: mpsc::UnboundedReceiver<SessionEvent>,
    out_tx: mpsc::UnboundedSender<NetherOut>,
}

/// Tâche et cartes propres à NetherNet.
struct NetherNetState {
    accepted_rx: mpsc::UnboundedReceiver<AcceptedNether>,
    peers: HashMap<SocketAddr, mpsc::UnboundedSender<NetherOut>>,
    _task: JoinHandle<()>,
}

/// Transport d'envoi unique du serveur.
pub struct Transport {
    raknet: RakNetServer,
    nether: Option<NetherNetState>,
}

impl Transport {
    /// Enveloppe un serveur RakNet déjà lié.
    pub fn new(raknet: RakNetServer) -> Self {
        Self {
            raknet,
            nether: None,
        }
    }

    /// Ajoute l'écoute NetherNet à un transport RakNet existant.
    ///
    /// En cas d'échec de liaison, l'erreur est journalisée et le serveur
    /// continue avec RakNet seul : un port occupé ne doit pas empêcher le
    /// serveur de démarrer.
    pub async fn with_nethernet(mut self, config: mc_rs_nethernet::Config) -> Self {
        match NetherServer::bind(config).await {
            Ok(mut server) => {
                let http_addr = server.http_addr();
                let (accepted_tx, accepted_rx) = mpsc::unbounded_channel();

                let task = tokio::spawn(async move {
                    loop {
                        match server.accept().await {
                            Ok(Some(peer)) => {
                                if !spawn_nether_peer(peer, &accepted_tx).await {
                                    break;
                                }
                            }
                            Ok(None) => break,
                            Err(error) => {
                                tracing::warn!(error = %error, "NetherNet accept failed");
                            }
                        }
                    }
                });

                tracing::info!("NetherNet listening on {} (TCP)", http_addr);
                self.nether = Some(NetherNetState {
                    accepted_rx,
                    peers: HashMap::new(),
                    _task: task,
                });
            }
            Err(error) => {
                tracing::error!(
                    error = %error,
                    "NetherNet bind failed, continuing with RakNet only"
                );
            }
        }
        self
    }

    /// Retourne le prochain pair accepté, NetherNet d'abord puis RakNet.
    pub fn accept(&mut self) -> Option<TransportPeer> {
        if let Some(nether) = self.nether.as_mut() {
            if let Ok(accepted) = nether.accepted_rx.try_recv() {
                nether.peers.insert(accepted.addr, accepted.out_tx);
                return Some(TransportPeer {
                    addr: accepted.addr,
                    event_rx: accepted.event_rx,
                    kind: TransportKind::NetherNet,
                });
            }
        }

        self.raknet.accept().map(|peer| TransportPeer {
            addr: peer.addr,
            event_rx: peer.event_rx,
            kind: TransportKind::RakNet,
        })
    }

    /// Libère la session NetherNet associée à `addr`, s'il y en a une.
    pub fn remove_nether_peer(&mut self, addr: &SocketAddr) {
        if let Some(nether) = self.nether.as_mut() {
            if let Some(tx) = nether.peers.remove(addr) {
                let _ = tx.send(NetherOut::Close);
            }
        }
    }

    /// Envoie un batch déjà encodé (`0xFE || charge`) à une session.
    ///
    /// `payload` est exactement ce que produit `Connection::prepare_for_send`.
    /// NetherNet transporte le batch sans le `0xFE`.
    pub fn send_to_session(
        &mut self,
        addr: &SocketAddr,
        payload: Vec<u8>,
        reliability: Reliability,
        immediate: bool,
    ) {
        if let Some(nether) = self.nether.as_mut() {
            if let Some(tx) = nether.peers.get(addr) {
                let body = if payload.first().is_some_and(|byte| *byte == 0xFE) {
                    &payload[1..]
                } else {
                    &payload[..]
                };
                let _ = tx.send(NetherOut::Batch(Bytes::copy_from_slice(body)));
                return;
            }
        }

        self.raknet
            .send_to_session(addr, payload, reliability, immediate);
    }

    /// Transport d'où vient `addr`.
    pub fn kind(&self, addr: &SocketAddr) -> TransportKind {
        if self
            .nether
            .as_ref()
            .is_some_and(|nether| nether.peers.contains_key(addr))
        {
            TransportKind::NetherNet
        } else {
            TransportKind::RakNet
        }
    }

    /// Nombre de sessions actives, tous transports confondus.
    pub fn session_count(&self) -> usize {
        self.raknet.session_count() + self.nether.as_ref().map_or(0, |nether| nether.peers.len())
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

/// Prépare les tâches de lecture et d'écriture d'un pair NetherNet.
///
/// Retourne `false` si la boucle d'acceptation doit s'arrêter (récepteur fermé).
async fn spawn_nether_peer(
    peer: NetherPeer,
    accepted_tx: &mpsc::UnboundedSender<AcceptedNether>,
) -> bool {
    let Some(addr) = peer.remote_addr().await else {
        tracing::warn!("NetherNet peer has no media address, dropping it");
        peer.close().await;
        return true;
    };

    let sender = peer.send_handle();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<NetherOut>();
    let (event_tx, event_rx) = mpsc::unbounded_channel::<SessionEvent>();

    // Écriture : un batch par message, ou fermeture demandée par le serveur.
    tokio::spawn(async move {
        while let Some(message) = out_rx.recv().await {
            match message {
                NetherOut::Batch(batch) => {
                    if sender.send(batch).await.is_err() {
                        break;
                    }
                }
                NetherOut::Close => {
                    sender.close();
                    break;
                }
            }
        }
    });

    // Lecture : préfixe `0xFE` pour réutiliser le décodage RakNet.
    tokio::spawn(async move {
        let mut peer = peer;
        loop {
            match peer.recv().await {
                Ok(Some(batch)) => {
                    let mut framed = Vec::with_capacity(batch.len() + 1);
                    framed.push(0xFE);
                    framed.extend_from_slice(&batch);
                    if event_tx.send(SessionEvent::Packet(framed)).is_err() {
                        break;
                    }
                }
                Ok(None) | Err(_) => {
                    let _ = event_tx.send(SessionEvent::Disconnected);
                    break;
                }
            }
        }
    });

    accepted_tx
        .send(AcceptedNether {
            addr,
            event_rx,
            out_tx,
        })
        .is_ok()
}
