//! Coupled material experiments. Positions and loads use SI units.
//! These solvers have no dependency on the renderer or runtime.
mod fabric;
mod thermal;
pub use fabric::{Fabric, FabricContact, FabricImpulse, GrabPoint, Particle, Sheet};
pub use thermal::{Environment, Exhaust, Patch, Substrate};

mod timber;
pub use timber::{SECTORS, Timber};
mod fluid;
mod mixture;
pub use fluid::{Basin, FloatSample, Liquid, Mode};
pub use mixture::Mixture;

mod plume;
pub use plume::{Cinder, Hotspot, MAX_CINDERS, MAX_PARCELS, Parcel, Plume};
mod camp;
mod transfer;
pub use camp::{Camp, Drop, Panel, Selection};
pub(crate) use transfer::Impact;
pub use transfer::LiquidBudget;
