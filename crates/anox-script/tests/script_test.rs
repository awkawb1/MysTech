use std::path::PathBuf;

use anox_script::{CineScript, NodeData, PathKind, ScriptError, ScriptFile};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn parses_cinemachronox_v18_tracks_and_evaluates_hermite_splines() {
    // 1 actor group (5 tracks: Cubic3D, Roll, Focus, Cmd, Scale3D) + 3 global tracks.
    let src = "\
# Script file for Cinemachronox Version 3
cineid:42
interrupt
script:Test Scene:18:1

block:Main:00000000
  path:0:Actor0:2:00000040:0:10:ffff00ff:2
    node:2:00000000:0:0 0 0:10 0 0:0:START
    node:2:00000000:2:20 10 0:10 0 0:0:END
  path:1:Roll:3:00000040:0:0:ff808080:2
    node:3:00000000:0:0:0:#
    node:3:00000000:2:90:0:#
  path:2:Focus:6:00000040:0:0:ff808080:2
    node:6:00000000:0:1:#
    node:6:00000000:1.5:3:#
  path:3:Cmd:4:00000040:0:0:ff808080:0
    node:4:00000000:0:newent=ob_bird_small;floor=0;lighting=0=.5=1=.3
    node:4:00000000:1.0:# none
  path:4:Scale:8:00000040:0:0:ff808080:2
    node:8:00000000:0:1 1 1:0 0 0:0:0
    node:8:00000000:2:3 3 3:0 0 0:0:#
  path:5:Global Cmd:4:00000040:0:0:ff808080:1
    node:4:00000000:0:sequence=5001:1;soundonce=test.wav
  path:6:FOV:7:00000040:0:0:ff808080:2
    node:7:00000000:0:90:0:#
    node:7:00000000:2:60:0:#
  path:7:Director:6:00000040:0:0:ff808080:1
    node:6:00000000:0:0:#
";

    let file = ScriptFile::parse(src.as_bytes()).expect("parse v18 script");
    let script = file.as_cinemachronox().expect("Cinemachronox variant");
    assert_eq!(script.cineid, Some(42));
    assert!(script.interrupt);
    assert_eq!(script.name, "Test Scene");
    assert_eq!(script.version, 18);
    assert_eq!(script.blocks.len(), 1);

    let block = script.primary_block().expect("primary block");
    assert_eq!(block.paths_per_group(), 5);
    assert_eq!(block.group_count(), 1);
    assert_eq!(block.active_groups().count(), 1);
    assert!((block.duration() - 2.0).abs() < 1e-5);

    let g0 = block.group(0).expect("group 0");
    assert!(g0.is_active());
    assert_eq!(g0.position.name, "Actor0");
    assert_eq!(g0.position.color, 0xffff_00ff);
    // Deliberate declared_count=0 vs 2 actual nodes on Cmd path (matching retail quirk).
    assert_eq!(g0.cmd.declared_count, 0);
    assert_eq!(g0.cmd.nodes.len(), 2);

    // Check labels: START / END preserved, `#` -> None.
    match &g0.position.nodes[0].data {
        NodeData::Cubic3D { label, .. } => assert_eq!(label.as_deref(), Some("START")),
        other => panic!("unexpected node data: {other:?}"),
    }
    match &g0.roll.nodes[0].data {
        NodeData::Roll { label, .. } => assert_eq!(label, &None),
        other => panic!("unexpected node data: {other:?}"),
    }

    // Check command splitting preserves colons inside command args and skips `# none`.
    let cmds0: Vec<&str> = g0.cmd.nodes[0].data.commands().collect();
    assert_eq!(
        cmds0,
        vec!["newent=ob_bird_small", "floor=0", "lighting=0=.5=1=.3"]
    );
    let cmds1: Vec<&str> = g0.cmd.nodes[1].data.commands().collect();
    assert!(cmds1.is_empty(), "comment command should be skipped");
    let global_cmds: Vec<&str> = block.global_cmd().unwrap().nodes[0]
        .data
        .commands()
        .collect();
    assert_eq!(global_cmds, vec!["sequence=5001:1", "soundonce=test.wav"]);

    // Hermite spline checks:
    // X goes 0 -> 20 in dt=2 with constant velocity m0=m1=10 -> linear x(t) = 10*t.
    // Y goes 0 -> 10 with zero end tangents -> at u=0.5, h01(0.5) = 0.5 -> y = 5.0.
    let p_start = g0.position.sample_vec3(-1.0).unwrap();
    let p_mid = g0.position.sample_vec3(1.0).unwrap();
    let p_end = g0.position.sample_vec3(5.0).unwrap();
    assert!((p_start[0] - 0.0).abs() < 1e-4 && (p_start[1] - 0.0).abs() < 1e-4);
    assert!((p_mid[0] - 10.0).abs() < 1e-4 && (p_mid[1] - 5.0).abs() < 1e-4);
    assert!((p_end[0] - 20.0).abs() < 1e-4 && (p_end[1] - 10.0).abs() < 1e-4);

    // Scalar splines (Roll & FOV) and step-held Focus.
    assert!((g0.roll.sample_scalar(1.0).unwrap() - 45.0).abs() < 1e-4);
    assert!((block.fov().unwrap().sample_scalar(1.0).unwrap() - 75.0).abs() < 1e-4);
    assert_eq!(g0.focus.sample_focus(0.5), Some(1));
    assert_eq!(g0.focus.sample_focus(1.5), Some(3));
    assert_eq!(block.director().unwrap().sample_focus(0.0), Some(0));

    // Scale3D spline.
    let s_mid = g0.scale.unwrap().sample_vec3(1.0).unwrap();
    assert!((s_mid[0] - 2.0).abs() < 1e-4);
}

#[test]
fn parses_command_list_and_rejects_malformed_cinemachronox() {
    let raw = b"soundonce=battle\\a.wav\r\nsoundonce=battle\\b.wav\r\n";
    let parsed = ScriptFile::parse(raw).expect("parse command list");
    assert_eq!(
        parsed,
        ScriptFile::CommandList(vec![
            "soundonce=battle\\a.wav".to_string(),
            "soundonce=battle\\b.wav".to_string(),
        ])
    );

    assert!(matches!(
        CineScript::parse(b"# Script file for Cinemachronox Version 3\ncineid:notanint\n"),
        Err(ScriptError::InvalidNumber { line: 2, .. })
    ));
    assert!(matches!(
        CineScript::parse(b"# Script file for Cinemachronox Version 3\n"),
        Err(ScriptError::MissingHeader)
    ));
}

#[test]
fn optional_retail_fixtures_parse_cleanly() {
    if let Some(bytes) = fixture("ambi_baltown.s") {
        let script = CineScript::parse(&bytes).expect("parse ambi_baltown.s");
        assert_eq!(script.version, 18);
        assert_eq!(script.cineid, Some(0));
        assert!(!script.interrupt);
        let block = script.primary_block().unwrap();
        assert_eq!(block.paths.len(), 353);
        assert_eq!(block.paths_per_group(), 5);
        assert_eq!(block.group_count(), 70);
        let bird = block.group(0).unwrap();
        assert_eq!(bird.position.name, "DedBird");
        assert_eq!(bird.position.nodes.len(), 42);
        let pos = bird.position.sample_vec3(2.0).unwrap();
        assert!(pos.iter().all(|c| c.is_finite()));
    }

    if let Some(bytes) = fixture("ambi_onegate.s") {
        let script = CineScript::parse(&bytes).expect("parse ambi_onegate.s");
        assert!(script.interrupt, "ambi_onegate.s should be interruptible");
        assert_eq!(
            script.primary_block().unwrap().fov().unwrap().kind,
            PathKind::Fov
        );
    }

    if let Some(bytes) = fixture("intro_battle1.s") {
        let script = CineScript::parse(&bytes).expect("parse v15 intro_battle1.s");
        assert_eq!(script.version, 15);
        let block = script.primary_block().unwrap();
        assert_eq!(block.paths.len(), 203);
        assert_eq!(block.paths_per_group(), 4);
        assert_eq!(block.group_count(), 50);
        assert!(block.group(0).unwrap().scale.is_none());
    }

    if let Some(bytes) = fixture("codebattlesounds.s") {
        let parsed = ScriptFile::parse(&bytes).expect("parse codebattlesounds.s");
        match parsed {
            ScriptFile::CommandList(lines) => {
                assert_eq!(lines.len(), 197);
                assert!(lines.iter().all(|l| l.starts_with("soundonce=")));
            }
            other => panic!("expected CommandList, got {other:?}"),
        }
    }
}
