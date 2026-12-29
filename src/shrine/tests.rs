use super::*;
fn sample() -> Zone {
    let v: Value = serde_json::from_str(include_str!("../../examples/micro.json")).unwrap();
    zone(&Rom::default(), &v["zone"]).unwrap()
}
#[test]
fn one_q12_step_changes_hidden_birth() {
    let z = sample();
    let t = Tape::new(1, 500).unwrap();
    for (dz, expected) in [(-32391, vec![(3, 12), (5, 14)]), (-32390, vec![(3, 12)])] {
        let p = [42 * Q + Q / 2, Q, dz - 480];
        let ops = [[0, 0, -Q], [Q, 0, 0]].map(|f| z.opportunity(p, f, z.node_at(p), 1, true));
        let result = update(
            &t,
            &z,
            &Branch::default(),
            Bits::ones(1) << 9,
            &ops,
            &Map::from([(1, 56)]),
            0,
        );
        let mut actual: Vec<_> = result
            .iter()
            .flat_map(|(branch, b)| b.numbers().into_iter().map(move |a| (branch.y, a)))
            .collect();
        actual.sort();
        assert_eq!(actual, expected);
    }
}
#[test]
fn first_birth_is_terminal_even_for_nonmetal() {
    let mut z = sample();
    z.groups = vec![Group {
        id: 30,
        tod: 2,
        attr: 1,
        delay: 3,
        entries: vec![(31, 5), (108, 5), (83, 5), (3, 1)],
    }];
    let t = Tape::new(1, 500).unwrap();
    let mut trace = vec![(33, [42 * Q, Q, -13 * Q], [-Q, 0, 0]); 150];
    let result = first_spawn(&t, &(Bits::ones(1) << 34), &z, &trace).unwrap();
    assert_eq!(result["worst_ms"], 3003);
    assert_eq!(result["births"][0]["species_offset"], 62);
    let both = first_spawn(&t, &(Bits::ones(2) << 34), &z, &trace).unwrap();
    assert_eq!(both["misses"], 1);
    assert_eq!(both["hits"], 1);
    assert_eq!(both["common"], false);
    trace.truncate(90);
    assert_eq!(
        first_spawn(&t, &(Bits::ones(1) << 34), &z, &trace).unwrap()["pending"],
        1
    )
}
