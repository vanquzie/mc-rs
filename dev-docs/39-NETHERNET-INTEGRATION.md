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
- **RakNet reste pour les clients ≤ 1.26.51** : UDP 19133, signalisation
  NetherNet sur TCP 19132, découverte UDP 7551.

## Façade `Transport` (faite)

`crates/mc-rs-server/src/transport.rs` : enveloppe `RakNetServer`, redéfinit
`send_to_session`, et délègue le reste (`accept`, `tick_sessions`,
`recv_and_process`, `session_count`) par `Deref`. `main.rs` ne connaît plus que
`transport`. Commit : `94d19a6`.

## Étapes restantes, dans l'ordre

1. **Config** : ajouter une section `[network]` (`nethernet`, `nethernet_port`,
   `raknet_port`, `nethernet_discovery`) à `ServerConfig` (`config.rs:162`) ;
   le port actuel est `[server].port` (`config.rs:348`).
2. **Dépendance** : `netherlink = { path = "../../netherlink" }` dans
   `crates/mc-rs-server/Cargo.toml`, et le bloc `[patch.crates-io]` `rtc` à la
   racine du workspace (Cargo ignore le patch d'une dépendance).
3. **État NetherNet dans la façade** : tâche possédant `netherlink::Server`,
   `HashMap<SocketAddr, NetherPeer>`, canal d'événements par peer.
4. **Entrée** : à l'accept NetherNet, créer la `Connection` et pousser
   `SessionEvent::Packet(0xFE || batch)` dans le même circuit que RakNet.
5. **Sortie** : `Transport::send_to_session` route vers le peer NetherNet
   (retirer le `0xFE`, envoyer via `Peer::send`).
6. **Login** : sauter `ServerToClientHandshake` sur ce transport.
7. **Statut** : `ServerData` construit depuis `CURRENT_PROTOCOL` /
   `MINECRAFT_VERSION`, poussé par `set_status` à chaque arrivée/départ.

## Validation

- `cargo test -p mc-rs-server` : 1 258 verts (état actuel, façade seule).
- `cargo clippy -p mc-rs-server --all-targets -- -D warnings` : propre.
- Après branchement : client réel, `NetworkSettings` puis `Login`, et log
  `run/logs/server.<date>.log`.
