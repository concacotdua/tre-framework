//! # tre-core
//!
//! Foundational types for the **Tre Framework** built around the `giong` async runtime:
//! - [`error`]: Stable `TRE-Qxxxx` diagnostic codes, RFC 9457 `problem+json` bodies, and fix hints.
//! - [`qrl`]: Deterministic QRL identities (`c_<hash>`) and DOM binding descriptors (`tre:on`).
//! - [`snapshot`]: Compact binary state codec (`TRES` v1) supporting primitives, `Map`, `Set`,
//!   `Date`, `BigInt`, `Bytes`, `SignalRef`, and `QrlRef` with base64url transport.
//! - [`manifest`]: Build manifest and Markov `Link` preload hint ranking.

pub mod error;
pub mod island;
pub mod manifest;
pub mod qrl;
pub mod snapshot;
pub mod template;

pub use error::{TreCode, TreError};
pub use island::{render_island_host, ClientHydrationMode, ClientIslandMeta};
pub use manifest::{ChunkMeta, EarlyHintEdge, RouteMeta, TreManifest};
pub use qrl::{ContainerId, QrlId, QrlRef, SignalId};
pub use snapshot::{Snapshot, SnapshotValue};
pub use template::{AotComponent, TemplateAttr, TemplateOp, TemplatePart};
