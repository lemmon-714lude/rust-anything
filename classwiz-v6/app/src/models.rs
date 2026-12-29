//! Model metadata (labels, sizes, LCD position, face art, key names,
//! indicator names), unchanged from v4 and embedded at build time.

use std::collections::HashMap;

use serde_json::Value;

#[derive(Clone)]
pub struct Model {
    pub label: String,
    pub ui: String,
    pub size: [f64; 2],
    pub screen: [f64; 3],
    pub face: String,
    pub names: Vec<(String, [i32; 2])>,
    pub indicators: Vec<String>,
}

pub struct Models {
    pub order: Vec<String>,
    pub by_id: HashMap<String, Model>,
}

const MODELS_JSON: &str = include_str!("../../assets/models.json");

pub fn load() -> Models {
    let root: Value = serde_json::from_str(MODELS_JSON).expect("models.json");
    let map = root.as_object().expect("models object");
    let mut order = Vec::new();
    let mut by_id = HashMap::new();
    for (id, v) in map {
        order.push(id.clone());
        let mut names = Vec::new();
        if let Some(obj) = v.get("names").and_then(|n| n.as_object()) {
            for (name, k) in obj {
                let ki = k.get(0).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let ko = k.get(1).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                names.push((name.clone(), [ki, ko]));
            }
        }
        let indicators = v
            .get("indicators")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .map(|s| s.as_str().unwrap_or_default().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let size = [
            v["size"][0].as_f64().unwrap_or(367.0),
            v["size"][1].as_f64().unwrap_or(635.0),
        ];
        let screen = [
            v["screen"][0].as_f64().unwrap_or(44.0),
            v["screen"][1].as_f64().unwrap_or(54.0),
            v["screen"][2].as_f64().unwrap_or(278.0),
        ];
        let m = Model {
            label: v["label"].as_str().unwrap_or(id).to_string(),
            ui: v["ui"].as_str().unwrap_or("EY").to_string(),
            size,
            screen,
            face: v["face"].as_str().unwrap_or("").to_string(),
            names,
            indicators,
        };
        by_id.insert(id.clone(), m);
    }
    Models { order, by_id }
}
