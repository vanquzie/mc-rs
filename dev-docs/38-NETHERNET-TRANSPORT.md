# 38 — Transport NetherNet (clients 1.26.60+)

> Statut : `netherlink` implémenté et testé (handshakes LAN et HTTP réels) ;
> aucun code dans mc-rs. Documentation du wrapper : dépôt **`netherlink`**.

## Constat

Depuis la 1.26.60, le client Bedrock n'ouvre plus de session RakNet sur
`UDP 19132` : il tente une connexion **NetherNet** (WebRTC : ICE + DTLS + SCTP +
data channels) négociée en HTTP sur le port du serveur, avec découverte LAN sur
`UDP 7551`. Mesures du 2026-12-03 avec un client 1.26.62.1 :

- `GET /v1/join` en clair sur `192.168.1.12:19132`, après un essai TLS ;
- diffusions `UDP 7551` toutes les ~2 s ;
- **aucun** paquet RakNet vers le serveur.

Conséquence : le travail protocole 2225 (paquets, palette, gameplay) reste
nécessaire, mais il est inatteignable tant qu'aucun point d'entrée NetherNet
n'existe. Le port 2225 n'est pas en cause.

## Décision

Ne pas implémenter NetherNet nous-mêmes. Utiliser l'implémentation Rust
maintenue `cinnabar-mc/nethernet` (Apache-2.0, fork actif de
`bedrock-crustaceans/nethernet`) au travers d'une **crate que nous possédons**,
`netherlink`, réutilisable hors de mc-rs.

Raisons :

- protocole large et sensible à l'interopérabilité (SDP `a=identity`, JWT ES384,
  ICE/DTLS/SCTP/DCEP) ;
- upstream testé avec de vraies captures et documenté pour les clients vanilla ;
- nous ne gardons que la surface utile : accepter un client, lire/écrire des
  batches, publier un statut.

Options écartées : implémentation maison (trop risquée), proxy Go (processus et
langage supplémentaires sur un téléphone 4 Go), `bedrock-net` de bout en bout
(doublonne notre codec/login/gameplay et exige un compilateur C).

Détail complet : dépôt `netherlink`, `docs/01-DECISION.md` et
`docs/02-UPSTREAM-EVALUATION.md`.

## Ce que `netherlink` fournit

- `Server`/`Peer` : batches Bedrock complets en `Bytes`, dans l'ordre ;
- signalisation HTTP (`GET /v1/join`, `POST /v1/join/{networkID}`) et découverte
  LAN 7551 ;
- statut (MOTD, protocole, version, joueurs) injecté par l'appelant ;
- identité serveur P-384 persistante (fichier PEM) ;
- aucune constante de jeu, aucun codec de paquets, aucun login.

## Intégration dans mc-rs

```
client 1.26.62 ──HTTP/WebRTC──> netherlink::Server ──Bytes──┐
                                                             ├─> décodeur / machine à états existants
client 1.26.50 ─────RakNet────> mc-rs-raknet ───batch───────┘
```

### Configuration (`server.toml`)

```toml
[network]
nethernet = true
nethernet_address = "0.0.0.0"
nethernet_port = 19132       # TCP signalisation ; WebRTC utilise un port UDP éphémère
nethernet_discovery = true   # UDP 7551

raknet = true
raknet_port = 19133          # libère 19132 pour la signalisation TCP
```

Les valeurs par défaut doivent démarrer sans édition ; si `nethernet` est actif
et que RakNet demande encore 19132, décaler RakNet en 19133 avec un avertissement
journalisé.

### Points de branchement

À localiser avant de coder :

1. l'endroit où `mc-rs-raknet` remet un batch décodé à `mc-rs-server` ;
2. la réception dans `crates/mc-rs-server/src/connection.rs` ;
3. le handle de session utilisé pour les envois et les broadcasts.

Cible : un `enum Transport { RakNet(..), NetherNet(netherlink::Peer) }` exposant
`recv`/`send`, le reste du serveur devenant agnostique.

### Règles

- **Pas de chiffrement applicatif** sur ce chemin : DTLS protège déjà la
  connexion et l'upstream désactive le chiffrement Bedrock. Sauter
  `ServerToClientHandshake` (à vérifier dans `connection.rs`).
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
| 19133 | UDP | RakNet (anciens clients) |

## Prérequis de build

- Dépendances en Git (les crates `nethernet`/`nethernet-tokio` ne sont pas
  publiées sur crates.io) : épingler une révision et commiter `Cargo.lock`.
- Le fork patche les crates `rtc` : la section `[patch.crates-io]` doit être
  répétée à la racine du workspace mc-rs (une section `[patch]` de dépendance est
  ignorée par Cargo).
- Édition 2024 ⇒ toolchain récente ; cible `aarch64-linux-android` à valider
  (NDK, `ring`, pas de cmake/OpenSSL).
- Détails et repli : `netherlink/docs/07-ANDROID-BUILD.md`.

## Validation

- `cargo test -p mc-rs-server` reste vert (1 258 tests) : RakNet intact.
- `netherlink` : `cargo test` vert (6 tests d'intégration + doctest), clippy
  `-D warnings`.
- Test d'intégration : statut identique entre pong RakNet et `GET /v1/join`.
- Critère manuel : client 1.26.62.1 réel — join par IP, spawn, déplacement,
  cassage, chat, déconnexion/reconnexion avec persistance.

## TODO

- [x] Créer la crate `netherlink` (voir son dépôt) ; handshakes LAN/HTTP testés.
- [ ] Build Android prouvé.
- [ ] Épingler les révisions et ajouter `[patch.crates-io]` à la racine.
- [ ] Localiser le point d'injection des batches et l'étape de chiffrement.
- [ ] Ajouter `[network]`, l'`enum Transport` et le statut partagé.
- [ ] Sauter `ServerToClientHandshake` sur NetherNet.
- [ ] Tester avec le vrai client ; mesurer RAM/CPU.
- [ ] Activer la découverte LAN et trancher l'écart de 72 octets.
- [ ] Mettre à jour `98-RUST-ARCHITECTURE.md`, `99-ROADMAP.md`,
      `02-NETWORK-RAKNET.md` (« clients ≤ 1.26.51 uniquement »).

## Références

- `netherlink/docs/` : décision, évaluation upstream, preuves de capture, API
  utilisée, API du wrapper, intégration, build Android, phases/tests, risques.
- `cinnabar-mc/nethernet` (Apache-2.0) et `bedrock-crustaceans/nethernet`.
- `cinnabar-mc/bedrock-net` (MIT) : couche login/packs, référence de test.
- `df-mc/go-nethernet` (MIT) : oracle indépendant.
