//! Doubloon's model layer.
//!
//! Everything here is platform-free and safe Rust: the odds maths, the treasure
//! catalogue, the append-only chest ledger, session statistics and the logic that
//! turns a screenshot into a counted chest. The Windows binary (`doubloon`) is a
//! thin shell around this crate, which is why the maths and the state machines
//! can be exercised without a screen, a game or a GPU.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod ledger;
pub mod locker;
pub mod menu;
pub mod model;
pub mod odds;
pub mod passes;
pub mod plan;
pub mod quests;
pub mod replay;
pub mod scan;
pub mod schedule;
pub mod screen;
pub mod stats;
pub mod time;
pub mod vision;

pub use catalog::{Category, Item, Reach, CATALOG};
pub use ledger::{Ledger, Record};
pub use model::{ChestEvent, ContainerType, Disposition, Source, TreasureFind};
pub use passes::{PassDef, PassState, PASSES};
pub use plan::Plan;
pub use quests::QuestState;
pub use replay::{Reconciliation, Summary, Transcript};
pub use scan::Reading;
pub use schedule::Schedule;
