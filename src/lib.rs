//! DQ9 AT v6 (research/at-video-constraints), native and WebAssembly.
use bits::Bits;
use ordered_float::OrderedFloat;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
type Time = OrderedFloat<f64>;
fn yes() -> bool {
    true
}
fn zeros() -> Vec<usize> {
    vec![0]
}
type Result<T> = std::result::Result<T, String>;
type Point = [i64; 3];
const Q: i64 = 4096;
macro_rules! ensure {
    ($c:expr,$s:expr) => {
        if !($c) {
            return Err($s.into());
        }
    };
}
macro_rules! read {
    ($v:expr,$t:ty) => {
        serde_json::from_value::<$t>(($v).clone())
            .map_err(|e| format!("{}: {e}", stringify!($v)))?
    };
    ($v:expr,$k:literal,$t:ty,$d:expr) => {
        if let Some(x) = ($v).get($k) {
            read!(x, $t)
        } else {
            $d
        }
    };
}
fn array(v: &Value) -> Result<&[Value]> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "missing or invalid array".into())
}
fn object(v: &Value) -> Result<&serde_json::Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| "missing or invalid object".into())
}
fn text(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| "expected string".into())
}
mod atlas;
mod bits;
mod field;
mod geo;
mod inverse;
mod ledger;
mod live;
mod micro;
mod passage;
mod pin;
mod projection;
mod rom;
mod shrine;
mod slide;
mod tape;
mod vision;
mod walk;
use geo::*;
use rom::Rom;
use tape::*;

#[derive(Clone)]
struct Node {
    id: usize,
    attr: usize,
    flags: usize,
    xyz: Point,
    adj: Vec<usize>,
}
#[derive(Clone)]
struct Group {
    id: usize,
    attr: usize,
    tod: usize,
    delay: i64,
    entries: Vec<(usize, usize)>,
}
#[derive(Clone)]
struct Zone {
    nodes: Vec<Node>,
    groups: Vec<Group>,
}
impl Zone {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.nodes.is_empty()
                && self
                    .nodes
                    .iter()
                    .all(|n| n.adj.iter().all(|&j| j < self.nodes.len())
                        && n.xyz.iter().all(|v| v.unsigned_abs() < 1 << 20)),
            "invalid nodes"
        );
        ensure!(
            self.groups.iter().map(|g| g.id).collect::<Set<_>>().len() == self.groups.len()
                && self.groups.iter().all(|g| g.delay.unsigned_abs() < 65536
                    && g.entries.len() < 65536
                    && g.entries.iter().all(|&(_, w)| w <= 65535)),
            "invalid encounter groups"
        );
        Ok(())
    }
    fn eligible(&self, attr: usize, tod: usize) -> Vec<&Group> {
        eligible(&self.groups, attr, tod)
    }
}
fn eligible(groups: &[Group], attr: usize, tod: usize) -> Vec<&Group> {
    let valid: Vec<_> = groups
        .iter()
        .filter(|g| !(g.tod == 0 && tod == 0 || g.tod == 1 && tod != 0))
        .collect();
    let filtered: Vec<_> = valid
        .iter()
        .copied()
        .filter(|g| g.attr == 0 || g.attr & attr != 0)
        .collect();
    if filtered.is_empty() { valid } else { filtered }
}
fn zone(rom: &Rom, v: &Value) -> Result<Zone> {
    let z = if v.is_object() {
        let mut nodes = vec![];
        for n in array(&v["nodes"])? {
            nodes.push(Node {
                id: read!(n["id"], usize),
                attr: read!(n["attr"], usize),
                flags: read!(n["flags"], usize),
                xyz: read!(n["xyz"], Point),
                adj: read!(n["adj"], Vec<usize>),
            })
        }
        let mut groups = vec![];
        for g in array(&v["groups"])? {
            groups.push(Group {
                id: read!(g["id"], usize),
                attr: read!(g["attr"], usize),
                tod: read!(g["tod"], usize),
                delay: read!(g["delay"], i64),
                entries: read!(g["entries"], Vec<(usize, usize)>),
            })
        }
        Zone { nodes, groups }
    } else {
        rom.zone(read!(v, usize))?
    };
    z.validate()?;
    Ok(z)
}

/// ROM bytes are borrowed only during construction. No filesystem or host RNG.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub struct Engine {
    rom: Rom,
    session: Option<micro::Session>,
    online: Option<live::Online>,
    vision: Option<vision::Vision>,
    survey: Option<vision::passage::Survey>,
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
impl Engine {
    #[cfg_attr(
        target_arch = "wasm32",
        wasm_bindgen::prelude::wasm_bindgen(constructor)
    )]
    pub fn new(bytes: &[u8]) -> std::result::Result<Engine, String> {
        Ok(Self {
            rom: if bytes.is_empty() {
                Rom::default()
            } else {
                Rom::load(bytes)?
            },
            session: None,
            online: None,
            vision: None,
            survey: None,
        })
    }
    pub fn frame(&mut self, pts: f64, rgba: &[u8]) -> std::result::Result<String, String> {
        self.vision
            .as_mut()
            .ok_or("initialize vision first")?
            .frame(&self.rom, self.online.as_mut(), pts, rgba)
            .map(|v| v.to_string())
    }
    pub fn scan(&mut self, pts: f64, rgba: &[u8]) -> std::result::Result<(), String> {
        self.survey
            .as_mut()
            .ok_or("initialize survey first")?
            .scan(pts, rgba)
    }
    pub fn passage_frame(&mut self, pts: f64, rgba: &[u8]) -> std::result::Result<String, String> {
        self.survey
            .as_mut()
            .ok_or("initialize survey first")?
            .frame(&self.rom, pts, rgba)
            .map(|v| v.to_string())
    }
    pub fn watch_title(&mut self, pts: f64, rgba: &[u8]) -> std::result::Result<String, String> {
        self.survey
            .as_mut()
            .ok_or("initialize survey first")?
            .watch_title(pts, rgba)
            .map(|v| v.to_string())
    }
    pub fn watch(&self, title: &str, rgba: &[u8]) -> std::result::Result<String, String> {
        let title = serde_json::from_str(title).map_err(|e| e.to_string())?;
        self.survey
            .as_ref()
            .ok_or("initialize survey first")?
            .watch(&title, rgba)
            .map(|v| v.to_string())
    }
    pub fn query(&mut self, request: &str) -> std::result::Result<String, String> {
        let v = serde_json::from_str(request).map_err(|e| format!("invalid JSON: {e}"))?;
        self.execute(v).map(|v| v.to_string())
    }
}
impl Engine {
    pub fn execute(&mut self, v: Value) -> Result<Value> {
        let op = v["op"].as_str().unwrap_or("solve");
        match op {
            "solve" => shrine::solve(&self.rom, &v),
            "vision" => {
                let vis = vision::Vision::new(&self.rom, &v)?;
                let info = vis.info();
                self.vision = Some(vis);
                Ok(info)
            }
            "passage_index" => vision::passage::index(&v),
            "survey" => {
                let survey = vision::passage::Survey::new(&self.rom, &v)?;
                let info = survey.report()?;
                self.survey = Some(survey);
                Ok(info)
            }
            "prepare_hall" => {
                self.survey
                    .as_mut()
                    .ok_or("initialize survey first")?
                    .prepare_hall(&self.rom)?;
                Ok(Value::Null)
            }
            "scan_result" | "passage_start" | "passage_finish" | "passage_solve" | "hall_solve"
            | "hall_floor" | "hall_resume" => {
                let survey = self.survey.as_mut().ok_or("initialize survey first")?;
                match op {
                    "scan_result" => survey.report(),
                    "passage_start" => survey.start(&v),
                    "passage_finish" => survey.finish(&v),
                    "hall_solve" => survey.hall_solve(&self.rom),
                    "hall_floor" => survey.hall_floor(&v),
                    "hall_resume" => survey.hall_resume(&self.rom, &v),
                    _ => survey.solve(&self.rom, &v),
                }
            }
            "pin_paths" => pin::infer(&self.rom, &v),
            "clock_cells" => Ok(json!(pin::clock_cells(
                &zone(&self.rom, &v["zone"])?,
                read!(v["increments"], Vec<i64>)
            )?)),
            "map_load" => atlas::load(&v),
            "load_route" => atlas::route(&v),
            "route_floor" | "pickup_timer" | "pickup_schedule" | "entry_floor" => {
                ledger::query(&self.rom, &v)
            }
            "online" => {
                self.online = Some(live::Online::new(&self.rom, &v)?);
                Ok(json!({"status":"ready","certified":false}))
            }
            "cue" | "observe" | "arrival" => self
                .online
                .as_mut()
                .ok_or("initialize online first")?
                .query(&self.rom, &v),
            "start" => {
                let session = micro::Session::new(&self.rom, &v)?;
                let out = session.decision();
                self.session = Some(session);
                Ok(out)
            }
            "update" | "transfer" | "feedback" | "explain" | "decision" | "hall_tracks" => self
                .session
                .as_mut()
                .ok_or("start a session first")?
                .query(&self.rom, &v),
            _ => Err(format!("unknown operation: {op}")),
        }
    }
}
