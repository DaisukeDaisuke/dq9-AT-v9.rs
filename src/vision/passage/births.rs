//! One empty-start hall episode. A repeated species, even after a gap or
//! with several boxes in one frame, only witnesses one ordinary birth.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Births {
    streaks: BTreeMap<usize, usize>,
    required: Vec<usize>,
}
impl Births {
    fn observe(&mut self, spots: &Value) {
        let seen: BTreeSet<_> = spots
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|hit| {
                let [id] = hit["bound"].as_array()?.as_slice() else {
                    return None;
                };
                id.as_u64().filter(|&s| s != 0).map(|s| s as usize)
            })
            .collect();
        self.streaks.retain(|id, _| seen.contains(id));
        for id in seen {
            let n = self.streaks.entry(id).or_default();
            *n += 1;
            if *n == 3 && !self.required.contains(&id) {
                self.required.push(id);
            }
        }
    }
}

// The exact field history stops at contact. This separate ledger counts only
// mandatory group/species draws since hall entry, never an AT candidate minimum.
#[derive(Default, Clone, Copy)]
enum Phase {
    #[default]
    Outside,
    Entrance,
    Field,
    Hud(f64),
    Battle,
    Exited,
}
#[derive(Default)]
pub(super) struct HallFloor {
    last: Option<f64>,
    phase: Phase,
    completed: usize,
    births: Births,
    events: Vec<Value>,
}
impl HallFloor {
    pub(super) fn update(&mut self, pts: f64, row: &Value) -> super::Result<Value> {
        if self.last.is_some_and(|t| pts <= t) {
            return Err("unordered hall observation".into());
        }
        use Phase::*;
        let map = row["map"].as_str();
        if map != Some("D04M02") || self.last.is_some_and(|t| pts - t > 0.15) {
            self.births.streaks.clear();
        }
        self.last = Some(pts);
        let mut event = match (self.phase, map) {
            (Outside | Entrance, Some("D04M01")) => {
                self.phase = Entrance;
                return Ok(Value::Null);
            }
            (Field, Some("battle")) => {
                self.phase = Hud(pts);
                return Ok(Value::Null);
            }
            // Require both the encounter HUD and subsequent map loss. A switch
            // cutscene alone cannot clear occupancy or create another birth.
            (Hud(contact), None) => {
                self.phase = Battle;
                // The touched normal symbol may be one we already saw.
                let gain = (2 * self.births.required.len()).max(2);
                self.completed += gain;
                let event = json!({"kind":"battle","contact":contact,"gain":gain,
                    "required":self.births.required,"battle_draws":null});
                self.births = Births::default();
                event
            }
            (phase, Some("D04M02")) => {
                let kind = match phase {
                    Entrance => "entry",
                    Battle => "return",
                    Field | Hud(_) => "sighting",
                    Outside | Exited => return Ok(Value::Null),
                };
                self.phase = Field;
                let before = self.births.required.len();
                self.births.observe(&row["spots"]);
                if kind == "sighting" && before == self.births.required.len() {
                    return Ok(Value::Null);
                }
                json!({"kind":kind,"required":self.births.required})
            }
            (Field | Hud(_) | Battle, Some("D04M03" | "D04M01" | "D04")) => {
                self.phase = Exited;
                return Ok(Value::Null);
            }
            _ => return Ok(Value::Null),
        };
        let lower = self.completed + 2 * self.births.required.len();
        event["pts"] = pts.into();
        event["lower"] = lower.into();
        self.events.push(event);
        Ok(json!({"lower":lower,"events":self.events,"certified":false,
            "origin":"D04M02_entry","assumes":["same_origin","ordinary_symbols","correct_sightings","empty_on_return"]}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switch_keeps_births_battle_resets_only_the_episode() {
        let mut floor = HallFloor::default();
        let mut step = |i: i32, map: &str| {
            let key = (!map.is_empty()).then_some(map);
            floor
                .update(
                    f64::from(i) / 10.,
                    &json!({"map":key,"spots":[{"bound":[7]}]}),
                )
                .unwrap()
        };
        step(0, "D04M01");
        for i in 1..3 {
            step(i, "D04M02");
        }
        assert_eq!(step(3, "D04M02")["lower"], 2);
        step(4, "");
        for i in 50..53 {
            assert!(step(i, "D04M02").is_null());
        }
        step(53, "battle");
        step(54, "battle");
        assert_eq!(step(55, "")["lower"], 2);
        step(56, "battle");
        step(57, "");
        assert_eq!(step(80, "D04M02")["lower"], 2);
        step(81, "D04M02");
        assert_eq!(step(82, "D04M02")["lower"], 4);
        step(83, "battle");
        assert_eq!(step(84, "")["lower"], 4);
    }
    #[test]
    fn contact_without_a_label_witnesses_one_birth_only_after_entry() {
        let mut floor = HallFloor::default();
        for (i, map) in ["D04M02", "battle", "D04M01", "D04M02", "battle"]
            .iter()
            .enumerate()
        {
            floor
                .update(i as f64, &json!({"map":map,"spots":[]}))
                .unwrap();
        }
        let result = floor.update(5., &json!({"map":null})).unwrap();
        assert_eq!(result["lower"], 2);
        assert_eq!(result["events"][1]["battle_draws"], Value::Null);
        assert!(floor.update(5., &json!({"map":"D04M02"})).is_err());
    }
    #[test]
    fn one_birth_despite_duplicate_boxes_and_reappearance() {
        let mut births = Births::default();
        let spots = json!([{"bound":[7]}, {"bound":[7]}, {"bound":[7]}]);
        births.observe(&spots);
        assert!(births.required.is_empty());
        for _ in 0..2 {
            for _ in 0..3 {
                births.observe(&spots);
            }
            births.observe(&json!([]));
        }
        assert_eq!(births.required, [7]);
    }
}
