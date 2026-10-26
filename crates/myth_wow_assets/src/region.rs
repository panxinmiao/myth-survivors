//! Native Myth region adapter. CPU geometry/collision is shared with the
//! standalone diagnostic exporter, so there is only one scene conversion path.
pub use wow_import::native_region::{decode_region, region_source_metadata, NativeRegion};
