//! Native Myth region adapter. CPU geometry/collision is shared with the
//! standalone diagnostic exporter, so there is only one scene conversion path.
pub use wow_import::native_region::{
    decode_region, decode_region_for, decode_region_for_with_progress, decode_region_with_progress,
    region_source_metadata, region_source_metadata_for, NativeRegion, RegionIdentity,
    RegionLoadProgress,
};
