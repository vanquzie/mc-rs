pub mod batch;
pub mod codec;
pub mod io;
pub mod packets;

/// Version du protocole réseau Bedrock supportée (Bedrock 1.26.60 à 1.26.66, protocole 2225).
///
/// Source : `.reference/bedrock-protocol-docs`, tags `v1.26.60` à `v1.26.66`
/// (`x-protocol-version` = 2225) ; confirmé par gophertunnel `v1.63.0` et Cloudburst `v2225`.
/// Seule source de vérité côté serveur et simulateur : ne jamais recopier la valeur en dur.
pub const CURRENT_PROTOCOL: i32 = 2225;

/// Version Minecraft correspondant à [`CURRENT_PROTOCOL`] (MOTD, version du serveur dans StartGame).
pub const MINECRAFT_VERSION: &str = "1.26.60";

/// Version de base du jeu annoncée dans StartGame et ResourcePackStack : `*`
/// demande au client les comportements de sa propre version, comme BDS
/// 1.26.52.3 (`dev-docs/34-BDS-RETRO-INGENIERIE.md`).
pub const BASE_GAME_VERSION: &str = "*";
