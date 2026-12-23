//! What a person points at on a page: where it is while they look for it, and once it is
//! taken a picture of it and the words that find it in the code.

use super::Run;
use serde_json::{json, Value};
use std::sync::Arc;

const POINT: &str = include_str!("point.js");
const MADE: &str = include_str!("made.js");
const WORLD: &str = "deckPoint";
/// The longest side of a picture, in pixels. An agent is shown no more of a larger one.
const SIDE: f64 = 1568.0;

pub(super) struct Spot { x: f64, y: f64, w: f64, h: f64 }

impl Spot {
    pub(super) fn of(v: &Value) -> Spot {
        let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
        Spot { x: n("x"), y: n("y"), w: n("w"), h: n("h") }
    }
}

async fn asks(run: &Run, page: &str, target: &str, call: String) -> Result<Value, String> {
    let world = run.cdp.ask(page, "Page.createIsolatedWorld", json!({ "frameId": target, "worldName": WORLD })).await?;
    let params = |expression: String| json!({ "expression": expression, "contextId": world["executionContextId"], "returnByValue": true });
    run.cdp.ask(page, "Runtime.evaluate", params(POINT.into())).await?;
    let said = run.cdp.ask(page, "Runtime.evaluate", params(format!("deckPoint.{call}"))).await?;
    if said.get("exceptionDetails").is_some() {
        return Err("The page could not be asked what is there.".into());
    }
    Ok(said["result"]["value"].clone())
}

/// What is under the mouse, to be outlined.
pub(super) async fn at(run: &Arc<Run>, page: &str, target: &str, spot: Spot) -> Result<Value, String> {
    let is = asks(run, page, target, format!("at({}, {})", spot.x, spot.y)).await?;
    Ok(json!({ "t": "pointed", "is": is }))
}

pub(super) async fn take(run: &Arc<Run>, page: &str, target: &str, Spot { x, y, w, h }: Spot) -> Result<Value, String> {
    let mut part = asks(run, page, target, format!("take({x}, {y}, {w}, {h})")).await?;
    if part.is_null() {
        return Err("There is nothing there.".into());
    }
    let ratio = part["ratio"].as_f64().unwrap_or(1.0).max(1.0);
    let clip = &part["clip"];
    let long = clip["width"].as_f64().unwrap_or(1.0).max(clip["height"].as_f64().unwrap_or(1.0)) * ratio;
    let mut clip = clip.clone();
    clip["scale"] = json!((SIDE / long).min(1.0));
    let shot = run.cdp.ask(page, "Page.captureScreenshot", json!({ "format": "png", "clip": clip })).await?;
    let made = format!("({MADE})({}, {})", part["middle"][0], part["middle"][1]);
    let made = run.cdp.ask(page, "Runtime.evaluate", json!({ "expression": made, "returnByValue": true })).await.unwrap_or_default();
    part["made"] = made["result"]["value"].clone();
    part["picture"] = shot["data"].clone();
    for inner in ["clip", "ratio", "middle"] {
        part.as_object_mut().map(|p| p.remove(inner));
    }
    Ok(json!({ "t": "part", "is": part }))
}
