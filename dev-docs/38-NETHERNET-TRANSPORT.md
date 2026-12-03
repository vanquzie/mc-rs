# 38 — Transport NetherNet (clients 1.26.60+)

> Statut : branché dans mc-rs (commit `aef6934`) et validé avec un client 1.26.62.1
> réel sur PC puis sur le téléphone arm64. Wrapper : **`vanquzie/mc-rs-nethernet`**.

## Constat

Depuis la 1.26.60, le client Bedrock n'ouvre plus de session RakNet sur
`UDP 19132` : il tente une connexion **NetherNet** (WebRTC : ICE + DTLS + SCTP +
data channels) négociée en HTTP sur le port du serveur, avec découverte LAN sur
`UDP 7551`. Mesures du 2026-12-03 avec un client 1.26.62.1 :

- `GET /v1/join` en clair sur `192.168.1.12:19132`, après un essai TLS ;
- diffusions `UDP 7551` toutes les ~2 s ;
- **aucun** paquet RakNet vers le serveur.

Conséquence : le travail protocole 2225 (paquets, palette, gameplay) reste
nécessaire mais inatteignable sans point d'entrée NetherNet.

## Décision

Ne pas implémenter NetherNet nous-mêmes. Utiliser l'implémentation Rust
maintenue `cinnabar-mc/nethernet` (Apache-2.0, fork actif de
`bedrock-crustaceans/nethernet`) au travers d'une **crate que nous possédons**,
`mc-rs-nethernet`, réutilisable hors de mc-rs.

Raisons :

- protocole large et sensible à l'interopérabilité (SDP `a=identity`, JWT ES384,
  ICE/DTLS/SCTP/DCEP) ;
- upstream testé avec de vraies captures et documenté pour les clients vanilla ;
- nous ne gardons que la surface utile : accepter un client, lire/écrire des
  batches, publier un statut.

Options écartées : implémentation maison (trop risquée), proxy Go (processus et
langage de plus sur un téléphone 4 Go), `bedrock-net` de bout en bout (doublonne
notre codec/login/gameplay et exige un compilateur C).

Détail : dépôt `mc-rs-nethernet` (README, CHANGELOG) ; le crate s'appelle
`mc_rs_nethernet` en Rust pour ne pas heurter le `nethernet` upstream.

## Ce que `mc-rs-nethernet` fournit

- `Server`/`Peer` : batches Bedrock complets en `Bytes`, dans l'ordre ;
- signalisation HTTP (`/v1/join`) et découverte LAN 7551 ;
- statut (MOTD, protocole, version, joueurs) injecté par l'appelant ;
- identité serveur P-384 persistante (fichier PEM) ;
- aucune constante de jeu, aucun codec de paquets, aucun login.

## Intégration dans mc-rs

```
client 1.26.62 ──HTTP/WebRTC──> mc-rs-nethernet ──Bytes──┐
                                                          ├─> décodeur / machine à états existants
client 1.26.50 ─────RakNet────> mc-rs-raknet ───batch───┘
```

### Configuration (`server.toml`)

```toml
[server]
port = 19132                 # UDP RakNet et TCP NetherNet partagent ce numéro

[network]
nethernet = true             # écoute NetherNet (TCP)
nethernet_discovery = true   # découverte LAN sur UDP 7551
```

Les valeurs par défaut démarrent sans édition. UDP et TCP peuvent écouter le
même numéro : un seul port à ouvrir, un seul à retenir.

### Points de branchement (faits)

`crates/mc-rs-server/src/transport.rs` :

1. `recv_and_process` reste RakNet ; `accept` draine NetherNet puis RakNet ;
2. un `TransportPeer { addr, event_rx, kind }` alimente `main.rs` ;
3. `send_to_session` retire le `0xFE` et pousse au `SessionSender` du pair ;
4. `remove_nether_peer` envoie `Close` au writer.

`Connection.transport` porte le type ; `handle_login` saute
`ServerToClientHandshake` sur NetherNet.

### Règles

- **Pas de chiffrement applicatif** sur ce chemin : DTLS protège déjà la
  connexion et l'upstream désactive le chiffrement Bedrock.
  `connection/login.rs` saute `ServerToClientHandshake` quand
  `Connection.transport` vaut NetherNet.
- **Compression inchangée** : toujours pilotée par `NetworkSettings`.
- **Login inchangé** : l'identité du joueur vient du paquet Login, pas du
  transport.
- **Statut unique** : `ServerData` depuis `CURRENT_PROTOCOL` et
  `MINECRAFT_VERSION`, poussé via `set_status()` ; le wrapper tamponne
  `session_id`, `transport_layer` et `connection_type`.
- **Un task tokio par pair**, `mpsc` vers la boucle existante, comme RakNet.

### Ports sur le téléphone

| Port | Protocole | Usage |
|------|-----------|-------|
| 19132 | TCP | signalisation HTTP(S) |
| éphémère | UDP | données WebRTC |
| 7551 | UDP | découverte LAN (optionnelle) |
| 19132 | UDP | RakNet (anciens clients) |

## Prérequis de build

- Dépendances en Git (les crates `nethernet`/`nethernet-tokio` ne sont pas
  publiées sur crates.io) : révisions épinglées, `Cargo.lock` commité.
- Le fork patche les crates `rtc` : la section `[patch.crates-io]` doit être
  répétée à la racine du workspace mc-rs (une section `[patch]` de dépendance est
  ignorée par Cargo).
- Édition 2024 ⇒ toolchain récente. Android arm64 se construit avec
  `cargo ndk -t arm64-v8a --platform 28 build --release -p mc-rs-server`
  (NDK 30, pas de cmake ni d'OpenSSL).
- Le binaire embarque ses données (`include_bytes!`) : seuls le binaire et un
  dossier d'exécution sont nécessaires sur le téléphone.

## Validation

- `cargo test -p mc-rs-server` : 1 258 verts ; clippy `-D warnings` propre.
- `mc-rs-nethernet` : 8 tests + 2 ignorés, `--ignored` vert, clippy et doc
  `-D warnings` propres, sur la toolchain 1.100.0 de la CI.
- Client réel 1.26.62.1 sur le PC : `RequestNetworkSettings` 2225, `Login`,
  `ResourcePacks completed`, puis InGame.
- Même client via le serveur arm64 sur le téléphone : entrée LAN visible et
  join réussi.

## TODO

- [x] Créer la crate `mc-rs-nethernet` ; handshakes LAN/HTTP testés.
- [x] Build Android prouvé (`aarch64-linux-android`, NDK 30).
- [x] Épingler les révisions et ajouter `[patch.crates-io]` à la racine.
- [x] Localiser l'injection des batches et l'étape de chiffrement.
- [x] Ajouter `[network]`, la façade `Transport` et le statut partagé.
- [x] Sauter `ServerToClientHandshake` sur NetherNet.
- [x] Tester avec le vrai client sur PC et sur téléphone.
- [ ] Rafraîchir `player_count` via `set_status` à chaque arrivée/départ.
- [ ] Trancher l'écart de 72 octets du datagramme de découverte.
- [ ] Mesurer RAM/CPU sur le téléphone, 1 à 3 joueurs.
- [ ] Mettre à jour `98-RUST-ARCHITECTURE.md`, `99-ROADMAP.md`,
      `02-NETWORK-RAKNET.md` (« clients ≤ 1.26.51 uniquement »).

## Références

- `mc-rs-nethernet` : README, CHANGELOG et tests d'intégration du wrapper.
- `cinnabar-mc/nethernet` (Apache-2.0) et `bedrock-crustaceans/nethernet`.
- `cinnabar-mc/bedrock-net` (MIT) : couche login/packs, référence de test.
- `df-mc/go-nethernet` (MIT) : oracle indépendant.
