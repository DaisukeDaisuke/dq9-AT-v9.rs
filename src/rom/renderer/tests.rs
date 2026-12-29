use super::*;
#[test]
#[ignore = "set DQ9_ROM to a local JPN ROM"]
fn bank() {
    let r = Rom::load(&std::fs::read(std::env::var("DQ9_ROM").unwrap()).unwrap()).unwrap();
    let ids = [20005, 20006, 7402]
        .into_iter()
        .flat_map(|z| {
            r.groups[&z]
                .iter()
                .flat_map(|g| g.entries.iter().filter(|x| x.1 > 0).map(|x| x.0))
        })
        .collect();
    let mut count = 0;
    views(&r, &ids, |v| {
        count += 1;
        assert!(v.image.iter().any(|c| c[3] > 0));
        assert!(v.bounds[0] > 0. && v.bounds[1] > 0.);
        assert!(v.name.starts_with(&v.species.to_string()));
    })
    .unwrap();
    assert_eq!(count, 2304)
}
