use std::fmt;

use serde::Deserialize;

use crate::database::db_interface::{ApiRequestDto, QueryParam};

/// `SELECT 1`: the cheapest round trip proving Postgres accepts queries.
///
/// Run through `SmartDatabase::fetch_scalar::<i32, _>` by the readiness probes and the startup
/// checks of the APIs (MAIR-423, moved from the APIs in MAIR-1245).
#[derive(Debug, Default, Clone, Copy, Deserialize)]
pub struct PingQueryView;

impl ApiRequestDto for PingQueryView {
    fn query_sql(&self) -> &'static str {
        "SELECT 1"
    }

    fn query_params(&self) -> &[QueryParam] {
        &[]
    }
}

impl fmt::Display for PingQueryView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PingQueryView")
    }
}

#[cfg(test)]
mod tests {
    use super::PingQueryView;
    use crate::database::db_interface::ApiRequestDto;

    #[test]
    fn ping_selects_one_without_parameter_nor_cache() {
        let view = PingQueryView;
        assert_eq!(view.query_sql(), "SELECT 1");
        assert_eq!(view.query_params().len(), 0);
        assert_eq!(view.cache_key(), None);
        assert_eq!(view.to_string(), "PingQueryView");
    }
}
