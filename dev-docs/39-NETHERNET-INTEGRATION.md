# 39 — Intégration NetherNet dans mc-rs

> Statut : façade `Transport` posée (RakNet seul, aucun changement de
> comportement, 1 258 tests verts). Capture réelle du client 1.26.62.1 obtenue.
> Le branchement NetherNet lui-même reste à faire.

## Ce qui est prouvé (2026-12-03, 16:02 UTC)

Un client **1.26.62.1** s'est connecté au wrapper (`netherlink`
`examples/capture`, PC `192.168.1.34:19132`, signalisation HTTP) :

- ICE connecté, DTLS/SCTP établis, identité signée reçue (xuid
  `2535433400261001`, pseudo `kurusano`) ;
- premier batch de 7 octets : `06 c1 01 00 00 08 b1` =
  `RequestNetworkSettings`, protocole **2225** ;
- le client referme ensuite : nous renvoyions sa propre requête.

Le format, le port et le transport sont donc validés par le vrai client, pas par
un bot. La suite dépend de mc-rs (répondre `NetworkSettings` puis `Login`), pas
du wrapper.

## Contrat d'octets (lu dans le code, pas deviné)

| Sens | Sur RakNet | Sur NetherNet |
| --- | --- | --- |
| sortie | `Connection::prepare_for_send` → `0xFE \|\| batch` | même chose **sans** le `0xFE` |
| entrée | `SessionEvent::Packet(0xFE \|\| batch)` | batch brut, **préfixer** `0xFE` avant `handle_raw_batch` |

- `handle_raw_batch` (`connection/mod.rs:396`) exige `0xFE` en premier octet et
  lit la compression selon l'état ; en `SessionStart` c'est `None`, ce qui
  correspond exactement au batch capturé (non compressé).
- Le data channel transporte donc le batch Bedrock tel quel, sans en-tête
  RakNet ni trame supplémentaire.
- `Reliability` n'a pas d'équivalent : la façade l'ignore pour NetherNet.

## Décisions

- **Clé d'identité = `SocketAddr`** (`peer.remote_addr()`), pour ne pas toucher
  `PlayerRegistry`, `connections` ni ~40 sites d'envoi. Limite connue : l'adresse
  UDP d'un peer WebRTC n'est stable qu'après ICE ; à revoir si un `PeerId`
  devient nécessaire.
- **Pas de chiffrement applicatif** : DTLS protège déjà. `ServerToClientHandshake`
  (`connection/login.rs:212`) et l'activation de la clé dans `prepare_for_send`
  doivent être sautés pour ce transport ; le décryptage de `handle_raw_batch`
  reste inactif puisque `encryption == None`.
- **RakNet reste pour les clients ≤ 1.26.51** : UDP 19132, comme la
  signalisation NetherNet sur TCP 19132 ; découverte UDP 7551. Un seul numéro à
  ouvrir puisque les protocoles diffèrent.

## Façade `Transport` (faite)

`crates/mc-rs-server/src/transport.rs` : enveloppe `RakNetServer`, redéfinit
`send_to_session`, et délègue le reste (`recv_and_process`, `tick_sessions`,
`session_count`) par `Deref`. `main.rs` ne connaît plus que `transport`.
Commits : `94d19a6` (façade), `34dc773` (crate), `aef6934` (NetherNet).

`Transport::accept` sert NetherNet d'abord puis RakNet ; un `TransportPeer`
porte `addr`, `event_rx` et `kind`. La tâche d'accept possède le `Server` et
transmet les pairs établis par `mpsc`, comme RakNet. `remove_nether_peer`
envoie `Close` au writer.

## Intégration (faite)

1. **Config** : `[network]` (`nethernet`, `nethernet_discovery`) ; le port est
   `[server].port`, partagé par les deux transports.
2. **Dépendance** : sous-module `crates/mc-rs-nethernet` (dépôt publié
   `vanquzie/mc-rs-nethernet`) et `[patch.crates-io]` `rtc` à la racine.
3. **Entrée** : `SessionEvent::Packet(0xFE || batch)` dans le même circuit que
   RakNet ; `Connection.transport` porte le type.
4. **Sortie** : `send_to_session` retire le `0xFE` et pousse au `SessionSender`.
5. **Login** : `handle_login` saute `ServerToClientHandshake` sur NetherNet et
   enchaîne `LoginSuccess` + `ResourcePacksInfo`.
6. **Statut** : `ServerData` construit depuis `CURRENT_PROTOCOL` /
   `MINECRAFT_VERSION` au bind.

Reste à faire : mettre `player_count` à jour via `Transport::set_status` à
chaque arrivée/départ (aujourd'hui figé au démarrage).

## Validation

- `cargo test -p mc-rs-server` : 1 258 verts ; clippy `-D warnings` propre.
- Client réel 1.26.62.1 sur le PC : `RequestNetworkSettings` 2225, `Login`,
  `ResourcePacks completed`, puis InGame.
- Client réel via le serveur arm64 sur le téléphone (Termux, port 19132) :
  apparaît dans la liste LAN et rejoint le monde.

