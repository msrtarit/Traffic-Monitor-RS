//! Choosing network adapters and turning byte counters into speeds.

use crate::config::Connection;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    /// Changes when Windows recreates the adapter.
    pub id: u64,
    pub index: u32,
    pub description: String,
    /// A real network card, as opposed to a VPN or virtual switch.
    pub hardware: bool,
    pub up: bool,
    pub received: u64,
    pub sent: u64,
}

/// Returns the adapters to add up. `route` is the index of the adapter Windows
/// uses for internet traffic, if there is one.
pub fn select<'a>(
    adapters: &'a [Adapter],
    connection: &Connection,
    route: Option<u32>,
) -> Vec<&'a Adapter> {
    match connection {
        Connection::Named(name) => adapters
            .iter()
            .filter(|a| a.description == *name)
            .take(1)
            .collect(),
        // Virtual adapters pass their traffic on to a physical one, so adding
        // them as well would count the same bytes twice.
        Connection::All => adapters.iter().filter(|a| a.up && a.hardware).collect(),
        Connection::Auto => adapters
            .iter()
            .find(|a| a.up && Some(a.index) == route)
            .or_else(|| {
                adapters
                    .iter()
                    .filter(|a| a.up)
                    .max_by_key(|a| a.received.saturating_add(a.sent))
            })
            .into_iter()
            .collect(),
    }
}

/// Bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speed {
    pub up: u64,
    pub down: u64,
}

/// Remembers the previous counters so that speeds can be worked out.
#[derive(Default)]
pub struct Meter {
    last: Vec<(u64, u64, u64)>,
}

impl Meter {
    /// `elapsed` is the time since the previous call. An adapter that was not
    /// measured last time, or whose counters went backwards, counts as zero.
    pub fn update(&mut self, adapters: &[&Adapter], elapsed: Duration) -> Speed {
        let (mut up, mut down) = (0u64, 0u64);
        for a in adapters {
            if let Some((_, received, sent)) = self.last.iter().find(|l| l.0 == a.id) {
                if a.received >= *received && a.sent >= *sent {
                    down += a.received - received;
                    up += a.sent - sent;
                }
            }
        }
        self.last = adapters
            .iter()
            .map(|a| (a.id, a.received, a.sent))
            .collect();
        let seconds = elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return Speed::default();
        }
        Speed {
            up: (up as f64 / seconds) as u64,
            down: (down as f64 / seconds) as u64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(id: u64, received: u64, sent: u64) -> Adapter {
        Adapter {
            id,
            index: id as u32,
            description: format!("Card {id}"),
            hardware: true,
            up: true,
            received,
            sent,
        }
    }

    fn ids(list: Vec<&Adapter>) -> Vec<u64> {
        list.iter().map(|a| a.id).collect()
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn auto_follows_the_route_then_the_busiest() {
        let mut list = [adapter(1, 10, 10), adapter(2, 900, 0), adapter(3, 5000, 0)];
        list[2].up = false;
        assert_eq!(ids(select(&list, &Connection::Auto, Some(1))), [1]);
        assert_eq!(ids(select(&list, &Connection::Auto, None)), [2]);
        assert_eq!(ids(select(&list, &Connection::Auto, Some(3))), [2]);
        assert!(select(&[], &Connection::Auto, Some(1)).is_empty());
    }

    #[test]
    fn all_skips_virtual_and_disconnected() {
        let mut list = [adapter(1, 0, 0), adapter(2, 0, 0), adapter(3, 0, 0)];
        list[1].hardware = false;
        list[2].up = false;
        assert_eq!(ids(select(&list, &Connection::All, None)), [1]);
    }

    #[test]
    fn named_matches_exactly_or_not_at_all() {
        let list = [adapter(1, 0, 0), adapter(2, 0, 0)];
        let pick = |n: &str| ids(select(&list, &Connection::Named(n.into()), Some(1)));
        assert_eq!(pick("Card 2"), [2]);
        assert!(pick("Card 9").is_empty());
    }

    #[test]
    fn speed_uses_the_real_elapsed_time() {
        let mut m = Meter::default();
        assert_eq!(
            m.update(&[&adapter(1, 5000, 700)], SECOND),
            Speed::default()
        );
        let s = m.update(&[&adapter(1, 9000, 900)], Duration::from_secs(2));
        assert_eq!(
            s,
            Speed {
                up: 100,
                down: 2000
            }
        );
    }

    #[test]
    fn switching_or_resetting_never_causes_a_spike() {
        let mut m = Meter::default();
        m.update(&[&adapter(1, 100, 100)], SECOND);
        let other = adapter(2, 1_000_000_000, 5);
        assert_eq!(m.update(&[&other], SECOND), Speed::default());
        assert_eq!(m.update(&[&adapter(2, 10, 0)], SECOND), Speed::default());
        assert_eq!(m.update(&[&adapter(2, 30, 0)], SECOND).down, 20);
        assert_eq!(
            m.update(&[&adapter(2, 90, 0)], Duration::ZERO),
            Speed::default()
        );
    }

    #[test]
    fn adds_adapters_and_ignores_a_new_one_once() {
        let mut m = Meter::default();
        m.update(&[&adapter(1, 0, 0)], SECOND);
        let s = m.update(&[&adapter(1, 10, 1), &adapter(2, 9999, 9999)], SECOND);
        assert_eq!(s, Speed { up: 1, down: 10 });
        let s = m.update(&[&adapter(1, 20, 2), &adapter(2, 10_009, 9999)], SECOND);
        assert_eq!(s, Speed { up: 1, down: 20 });
    }
}
