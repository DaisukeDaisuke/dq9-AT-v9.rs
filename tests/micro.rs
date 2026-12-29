//! Port of v6 tests/test_micro_slide.py, through the public transport.
use dq9_at::Engine;
use serde_json::{Value, json};
const Q: i64 = 4096;
fn start() -> Value {
    serde_json::from_str(include_str!("../examples/micro.json")).unwrap()
}
fn new(v: Value) -> Engine {
    let mut e = Engine::new(&[]).unwrap();
    e.execute(v).unwrap();
    e
}
fn mon() -> Value {
    json!({"track":1,"species":[56],"relative":[-5*Q,-4*Q,2*Q,4*Q]})
}
fn other() -> Value {
    json!({"track":2,"species":[56],"relative":[-9*Q,-7*Q,-6*Q,-4*Q]})
}
fn update(a: usize, b: usize, lanes: i64, pickup: &[usize], frames: Value) -> Value {
    let mut segments = json!({});
    for i in 0..lanes {
        let p = [42 * Q, Q, -8 * Q + i];
        let ticks=(a+1..=b).map(|t|json!({"pts":t as f64/20.,"xyz":p,"home":0,"facing":if t<=20{[-Q,0,0]}else{[0,0,-Q]},"tod":1,"true_ms":50,"effective_ms":50,"pickup":if pickup.contains(&t){vec![0,2]}else{vec![0]}})).collect::<Vec<_>>();
        segments[i.to_string()] = json!({"ticks":ticks,"xyz":p})
    }
    json!({"op":"update","pts":b as f64/20.,"segments":segments,"frames":frames})
}
fn run(e: &mut Engine, v: Value) -> Value {
    serde_json::from_str(&e.query(&v.to_string()).unwrap()).unwrap()
}
fn feedback(e: &mut Engine) -> Value {
    run(e, json!({"op":"feedback"}))
}
#[test]
fn hidden_occupant_and_past_pose() {
    let mut e = new(start());
    assert_eq!(
        run(&mut e, update(0, 20, 2, &[], json!([[]])))["distinct_A"],
        24
    );
    let first = run(&mut e, update(20, 40, 2, &[], json!([[mon()]])));
    assert_eq!(first["lanes"], 1);
    assert_eq!(
        feedback(&mut e)[2]["0"],
        json!([14, 16, 25, 27, 28, 29, 36])
    );
    let last = run(&mut e, update(40, 41, 1, &[], json!([[other()]])));
    assert_eq!(last["current_AT"], 28);
    assert_eq!(last["certified"], false);
    assert_eq!(
        feedback(&mut e),
        json!([{"0":[23]},{"0":[25]},{"0":[28]},{"0":[28]}])
    );
    let w = run(&mut e, json!({"op":"explain","a":28}));
    assert_eq!(w["births"][0]["B"], 25);
    assert_eq!(w["births"][1]["B"], 28);
    assert_eq!(first["distinct_A"], 7)
}
#[test]
fn frames_are_not_cross_products() {
    let mut e = new(start());
    let mut a = other();
    a["species"] = json!([1]);
    let mut b = mon();
    b["species"] = json!([1]);
    run(
        &mut e,
        update(0, 40, 2, &[], json!([[mon(), a], [b, other()]])),
    );
    assert!(
        !feedback(&mut e)[1]["0"]
            .as_array()
            .unwrap()
            .contains(&json!(28))
    );
    for (i, obs) in [mon(), other()].into_iter().enumerate() {
        let mut req = update(40, 40, 1, &[], json!([[obs]]));
        req["pts"] = json!(2.01 + i as f64 / 100.);
        assert_eq!(run(&mut e, req)["status"] == "CONTRADICTION", i == 1)
    }
}
#[test]
fn reread_after_reconvergence() {
    let mut e = new(start());
    run(&mut e, update(0, 20, 2, &[2], json!([[]])));
    run(&mut e, update(20, 40, 2, &[21, 40], json!([[mon()]])));
    let mut last = update(40, 40, 1, &[], json!([[other()]]));
    last["pts"] = json!(2.01);
    run(&mut e, last);
    let mut x = 1u32;
    let raw: Vec<_> = (0..64)
        .map(|_| {
            let n = (x >> 16) & 32767;
            x = x.wrapping_mul(0x41c64e6d).wrapping_add(0x3039);
            n
        })
        .collect();
    let mut paths = std::collections::BTreeMap::<usize, Vec<[usize; 4]>>::new();
    for z in 8..32 {
        for pre in [0, 2] {
            for mid in [0, 2] {
                let b1 = z + pre + 2;
                let b2 = b1 + mid + 3;
                if [b1, b2].iter().all(|&b| (10924..20286).contains(&raw[b])) {
                    for a in [b2, b2 + 2] {
                        paths.entry(a).or_default().push([z, b1, a, a])
                    }
                }
            }
        }
    }
    assert_eq!(
        feedback(&mut e)[3]["0"],
        json!(paths.keys().collect::<Vec<_>>())
    );
    for (a, ps) in paths {
        let h = run(&mut e, json!({"op":"feedback","current":[a]}));
        for i in 0..4 {
            assert_eq!(
                h[i]["0"],
                json!(
                    ps.iter()
                        .map(|p| p[i])
                        .collect::<std::collections::BTreeSet<_>>()
                )
            )
        }
        let w = run(&mut e, json!({"op":"explain","a":a}));
        assert!(ps.iter().any(|p| json!(p) == w["cuts"]))
    }
}
#[test]
fn reset_does_not_drop_support() {
    let mut e = new(start());
    run(&mut e, update(0, 40, 2, &[], json!([[mon()]])));
    let prev = feedback(&mut e);
    let mut req = json!({"op":"transfer","pts":3,"zone":start()["zone"],"rules":start()["rules"],"entries":{"0":{"xyz":[42*Q,Q,-8*Q],"clock":950}}});
    assert_eq!(run(&mut e, req.clone())["reason"], "unknown_transition");
    assert_eq!(prev, feedback(&mut e));
    req["gaps"] = json!([0, 2]);
    run(&mut e, req);
    let mut r = update(60, 61, 1, &[], json!([[other()]]));
    r["segments"]["0"]["ticks"][0]["facing"] = json!([-Q, 0, 0]);
    run(&mut e, r);
    let h = feedback(&mut e);
    for a in h[3]["0"].as_array().unwrap() {
        let w = run(&mut e, json!({"op":"explain","a":a}));
        assert_eq!(w["Y"], 2);
        assert_eq!(w["births"][1]["tracks"], json!([1]));
        assert_eq!(w["births"][2]["B"], *a);
        assert_eq!(w["births"][2]["epoch"], 2)
    }
}
#[test]
fn limits_are_transactional() {
    for (key, n, reason) in [
        ("graph_budget", 2, "feedback_budget"),
        ("cap", 32, "draw_budget"),
    ] {
        let mut cfg = start();
        cfg[key] = json!(n);
        let mut e = new(cfg);
        let old = feedback(&mut e);
        let d = run(&mut e, update(0, 40, 2, &[], json!([[mon()]])));
        assert_eq!(d["reason"], reason);
        assert_eq!(d["status"], "UNRESOLVED");
        assert_eq!(d["current_AT"], Value::Null);
        assert_eq!(feedback(&mut e), old)
    }
}
#[test]
fn twenty_thousand_window() {
    let nodes:Vec<_>=(0..11).map(|i|json!({"id":i,"xyz":[8*i,0,0],"adj":if i<10{vec![i+1]}else{vec![]},"flags":0,"attr":1})).collect();
    let mut e = new(
        json!({"op":"start","seed":1,"cap":20050,"zone":{"nodes":nodes,"groups":[{"id":20,"attr":3,"tod":0,"delay":0,"entries":[[88,6],[51,3],[10,4],[147,4]]}]},"origins":{"route":{"entry_window":[0,19999]}}}),
    );
    let mut x = 1u32;
    let mut next = || {
        x = x.wrapping_mul(0x41c64e6d).wrapping_add(0x3039);
        (x >> 16) & 32767
    };
    for _ in 0..1234 {
        next();
    }
    for i in 0..10 {
        next();
        let s = match next().saturating_sub(1) * 17 / 32767 {
            0..=5 => 88,
            6..=8 => 51,
            9..=12 => 10,
            _ => 147,
        };
        let p = [8 * i * Q, 0, 0];
        let ticks:Vec<_>=(1..=20).map(|t|json!({"pts":20*i+t,"xyz":p,"home":i,"facing":[Q,0,0],"tod":1,"true_ms":50,"effective_ms":0})).collect();
        let r = run(
            &mut e,
            json!({"op":"update","pts":20*(i+1),"segments":{"route":{"ticks":ticks,"xyz":p}},"frames":[[{"track":i+1,"species":[s],"relative":[7*Q,9*Q,-Q,Q]}]]}),
        );
        if i == 9 {
            assert_eq!(r["current_AT"], 1254)
        }
    }
    assert_eq!(feedback(&mut e)[0]["route"], json!([1234]))
}
