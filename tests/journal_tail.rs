use std::fs::{self, File, OpenOptions};
use std::io::Write;

use context_radar_mcp::ledger::journal_tail::{
    find_after_last_checkpoint_offset, transcript_full_path, transcript_path, JournalTailCache,
};

#[test]
fn journal_tail_skips_oversized_jsonl_line_without_oom() {
    let td = tempfile::tempdir().unwrap();
    let cid = "70000000-0000-0000-0000-000000000777";
    let tpath = transcript_path(td.path(), cid);
    fs::create_dir_all(tpath.parent().unwrap()).unwrap();
    {
        let mut f = File::create(&tpath).unwrap();
        writeln!(
            f,
            "{{\"step_index\":1,\"type\":\"USER_INPUT\",\"user_request\":\"before\"}}"
        )
        .unwrap();
        f.write_all(b"{\"step_index\":2,\"type\":\"TOOL_OUTPUT\",\"payload\":\"")
            .unwrap();
        let chunk = vec![b'a'; 1024 * 1024];
        for _ in 0..17 {
            f.write_all(&chunk).unwrap();
        }
        f.write_all(b"\"}\n").unwrap();
        writeln!(
            f,
            "{{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"response\":\"after\"}}"
        )
        .unwrap();
    }
    let mut cache = JournalTailCache::new(16);
    let entries = cache.get_active_window(td.path(), cid);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].step_index, 1);
    assert_eq!(entries[1].step_index, 3);
    let stypes = cache.get_step_types(td.path(), cid);
    assert_eq!(stypes.get(&1).map(String::as_str), Some("USER_INPUT"));
    assert_eq!(stypes.get(&2).map(String::as_str), Some("TOOL_OUTPUT"));
    assert_eq!(stypes.get(&3).map(String::as_str), Some("PLANNER_RESPONSE"));
}

#[test]
fn incremental_mid_write_append_and_unterminated_eof_tail_stay_exact() {
    let td = tempfile::tempdir().unwrap();
    let cid = "70000000-0000-0000-0000-000000000778";
    let tpath = transcript_path(td.path(), cid);
    fs::create_dir_all(tpath.parent().unwrap()).unwrap();

    let line1 = b"{\"step_index\":1,\"type\":\"USER_INPUT\",\"content\":\"first request\"}\n";
    let line2_head = b"{\"step_index\":2,\"type\":\"PLANNER_RESPONSE\",\"content\":\"streaming {\\\"step_index\\\":999,\\\"type\\\":\\\"USER_INPUT\\\"} and ";
    let line2_tail = b"more text \\\"step_index\\\":888,\\\"type\\\":\\\"CHECKPOINT\\\"\"}\n";
    let line3 = b"{\"step_index\":3,\"type\":\"USER_INPUT\",\"content\":\"follow up\"}\n";

    {
        let mut f = File::create(&tpath).unwrap();
        f.write_all(line1).unwrap();
        f.write_all(line2_head).unwrap();
        f.flush().unwrap();
    }

    let mut cache = JournalTailCache::new(16);
    let win_p1 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win_p1.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(cache.get_active_window(td.path(), cid), win_p1);

    let st_p1 = cache.get_step_types(td.path(), cid);
    assert_eq!(st_p1.len(), 1);
    assert_eq!(st_p1.get(&1).map(String::as_str), Some("USER_INPUT"));
    assert!(!st_p1.contains_key(&2));
    assert_eq!(cache.get_step_types(td.path(), cid), st_p1);

    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(line2_tail).unwrap();
        f.write_all(line3).unwrap();
        f.flush().unwrap();
    }

    let win_p2 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win_p2.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(win_p2[1].snippet_long.contains("streaming"));

    let st_p2 = cache.get_step_types(td.path(), cid);
    assert_eq!(st_p2.len(), 3);
    assert_eq!(st_p2.get(&1).map(String::as_str), Some("USER_INPUT"));
    assert_eq!(st_p2.get(&2).map(String::as_str), Some("PLANNER_RESPONSE"));
    assert_eq!(st_p2.get(&3).map(String::as_str), Some("USER_INPUT"));
    assert!(!st_p2.contains_key(&999));
    assert!(!st_p2.contains_key(&888));

    let line4_no_nl =
        b"{\"step_index\":4,\"type\":\"PLANNER_RESPONSE\",\"content\":\"no trailing newline\"}";
    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(line4_no_nl).unwrap();
        f.flush().unwrap();
    }

    let win_p3 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win_p3.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(
        cache
            .get_active_window(td.path(), cid)
            .iter()
            .map(|e| e.step_index)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );

    let st_p3 = cache.get_step_types(td.path(), cid);
    assert_eq!(st_p3.get(&4).map(String::as_str), Some("PLANNER_RESPONSE"));
    assert_eq!(cache.get_step_types(td.path(), cid), st_p3);

    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(
            b"\n{\"step_index\":5,\"type\":\"USER_INPUT\",\"content\":\"after newline\"}\n",
        )
        .unwrap();
        f.flush().unwrap();
    }

    let win_p4 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win_p4.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    let st_p4 = cache.get_step_types(td.path(), cid);
    assert_eq!(st_p4.len(), 5);
    assert_eq!(st_p4.get(&5).map(String::as_str), Some("USER_INPUT"));

    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(b"{\"step_index\":6,\"type\":\"CHECKPOINT\",\"content\":\"summary\"}")
            .unwrap();
        f.flush().unwrap();
    }
    assert!(cache.get_active_window(td.path(), cid).is_empty());
    assert!(cache.get_active_window(td.path(), cid).is_empty());
    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(b"\n{\"step_index\":7,\"type\":\"USER_INPUT\",\"content\":\"post compact\"}\n")
            .unwrap();
        f.flush().unwrap();
    }
    let win_p5 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win_p5.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![7]
    );
    let st_p5 = cache.get_step_types(td.path(), cid);
    assert_eq!(st_p5.get(&6).map(String::as_str), Some("CHECKPOINT"));
    assert_eq!(st_p5.get(&7).map(String::as_str), Some("USER_INPUT"));
}

#[test]
fn mid_write_oversized_eof_line_without_newline_does_not_park_mid_line() {
    let td = tempfile::tempdir().unwrap();
    let cid = "70000000-0000-0000-0000-000000000779";
    let tpath = transcript_path(td.path(), cid);
    fs::create_dir_all(tpath.parent().unwrap()).unwrap();

    let line1 = b"{\"step_index\":1,\"type\":\"USER_INPUT\",\"content\":\"start\"}\n";
    let giant_head = b"{\"step_index\":2,\"type\":\"TOOL_OUTPUT\",\"payload\":\"";
    {
        let mut f = File::create(&tpath).unwrap();
        f.write_all(line1).unwrap();
        f.write_all(giant_head).unwrap();
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..17 {
            f.write_all(&chunk).unwrap();
        }
        f.flush().unwrap();
    }

    let mut cache = JournalTailCache::new(16);
    let win1 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win1.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1]
    );
    let st1 = cache.get_step_types(td.path(), cid);
    assert_eq!(st1.len(), 1);
    assert_eq!(st1.get(&1).map(String::as_str), Some("USER_INPUT"));
    assert!(!st1.contains_key(&2));

    {
        let mut f = OpenOptions::new().append(true).open(&tpath).unwrap();
        f.write_all(b"{\\\"step_index\\\":777,\\\"type\\\":\\\"USER_INPUT\\\"}\"}\n")
            .unwrap();
        f.write_all(b"{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"content\":\"done\"}\n")
            .unwrap();
        f.flush().unwrap();
    }

    let win2 = cache.get_active_window(td.path(), cid);
    assert_eq!(
        win2.iter().map(|e| e.step_index).collect::<Vec<_>>(),
        vec![1, 3]
    );
    let st2 = cache.get_step_types(td.path(), cid);
    assert_eq!(st2.len(), 3);
    assert_eq!(st2.get(&1).map(String::as_str), Some("USER_INPUT"));
    assert_eq!(st2.get(&2).map(String::as_str), Some("TOOL_OUTPUT"));
    assert_eq!(st2.get(&3).map(String::as_str), Some("PLANNER_RESPONSE"));
    assert!(!st2.contains_key(&777));
}

#[test]
fn find_after_last_checkpoint_handles_oversized_carry_and_eof_checkpoints() {
    let td = tempfile::tempdir().unwrap();
    let path = td.path().join("ckpt_test.jsonl");

    let cp1 = b"{\"step_index\":1,\"type\":\"CHECKPOINT\",\"content\":\"real cp\"}\n";
    let expected_after_cp1 = cp1.len() as u64;
    {
        let mut f = File::create(&path).unwrap();
        f.write_all(cp1).unwrap();
        f.write_all(b"{\"step_index\":2,\"type\":\"TOOL_OUTPUT\",\"note\":\"mentions CHECKPOINT here\",\"blob\":\"")
            .unwrap();
        let chunk = vec![b'z'; 512 * 1024];
        for _ in 0..9 {
            f.write_all(&chunk).unwrap();
        }
        f.write_all(b"\"}\n").unwrap();
        f.write_all(b"{\"step_index\":3,\"type\":\"USER_INPUT\",\"content\":\"tail\"}\n")
            .unwrap();
    }
    {
        let mut f = File::open(&path).unwrap();
        let sz = f.metadata().unwrap().len();
        assert_eq!(
            find_after_last_checkpoint_offset(&mut f, sz),
            expected_after_cp1
        );
    }

    {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"step_index\":4,\"type\":\"CHECKPOINT\",\"content\":\"eof cp\"}")
            .unwrap();
    }
    let eof_cp_size = fs::metadata(&path).unwrap().len();
    {
        let mut f = File::open(&path).unwrap();
        assert_eq!(
            find_after_last_checkpoint_offset(&mut f, eof_cp_size),
            eof_cp_size
        );
    }

    {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"\n{\"step_index\":5,\"type\":\"CHECKPOINT\",\"content\":\"mid-write")
            .unwrap();
    }
    {
        let mut f = File::open(&path).unwrap();
        let sz = f.metadata().unwrap().len();
        assert_eq!(
            find_after_last_checkpoint_offset(&mut f, sz),
            eof_cp_size + 1
        );
    }
}

#[test]
fn hydrate_truncated_entries_handles_out_of_order_partial_eof_and_symlinks() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    let td = tempfile::tempdir().unwrap();
    let cid = "70000000-0000-0000-0000-000000000780";
    let tpath = transcript_path(td.path(), cid);
    let fpath = transcript_full_path(td.path(), cid);
    fs::create_dir_all(tpath.parent().unwrap()).unwrap();

    let compact = concat!(
        "{\"step_index\":1,\"type\":\"USER_INPUT\",\"content\":\"short1\",\"truncated_fields\":[\"content\"]}\n",
        "{\"step_index\":2,\"type\":\"PLANNER_RESPONSE\",\"content\":\"short2\",\"truncated_fields\":[\"content\"]}\n",
        "{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"content\":\"short3\",\"truncated_fields\":[\"content\"]}\n",
    );
    fs::write(&tpath, compact).unwrap();

    let full = concat!(
        "{\"step_index\":5,\"type\":\"PLANNER_RESPONSE\",\"content\":\"future step five\"}\n",
        "{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"content\":\"hydrated full three\"}\n",
        "{\"meta\":{\"step_index\":99},\"step_index\":2,\"type\":\"PLANNER_RESPONSE\",\"content\":\"hydrated full two\"}\n",
        "{\"step_index\":1,\"type\":\"USER_INPUT\",\"content\":\"mid-write partial one"
    );
    fs::write(&fpath, full).unwrap();

    let mut cache = JournalTailCache::new(16);
    let mut entries = cache.get_active_window(td.path(), cid);
    assert_eq!(entries.len(), 3);

    cache.hydrate_truncated_entries(td.path(), cid, &mut entries, 1, 3);
    assert_eq!(entries[0].snippet_short, "short1");
    assert_eq!(entries[1].snippet_long, "hydrated full two");
    assert_eq!(entries[2].snippet_long, "hydrated full three");

    let full_ahead_ckpt = concat!(
        "{\"step_index\":1,\"type\":\"USER_INPUT\",\"content\":\"hydrated full one\"}\n",
        "{\"step_index\":2,\"type\":\"PLANNER_RESPONSE\",\"content\":\"hydrated full two\"}\n",
        "{\"step_index\":3,\"type\":\"PLANNER_RESPONSE\",\"content\":\"hydrated full three\"}\n",
        "{\"step_index\":4,\"type\":\"CHECKPOINT\",\"content\":\"ahead summary\"}\n",
    );
    fs::write(&fpath, full_ahead_ckpt).unwrap();
    let mut entries_ckpt = cache.get_active_window(td.path(), cid);
    cache.hydrate_truncated_entries(td.path(), cid, &mut entries_ckpt, 1, 3);
    assert_eq!(entries_ckpt[0].snippet_short, "hydrated full one");
    assert_eq!(entries_ckpt[1].snippet_long, "hydrated full two");
    assert_eq!(entries_ckpt[2].snippet_long, "hydrated full three");

    #[cfg(unix)]
    {
        let outside = td.path().join("outside_full.jsonl");
        fs::rename(&fpath, &outside).unwrap();
        symlink(&outside, &fpath).unwrap();
        let mut entries_sym = cache.get_active_window(td.path(), cid);
        cache.hydrate_truncated_entries(td.path(), cid, &mut entries_sym, 1, 3);
        assert_eq!(entries_sym[0].snippet_short, "short1");

        let outside_t = td.path().join("outside_t.jsonl");
        fs::rename(&tpath, &outside_t).unwrap();
        symlink(&outside_t, &tpath).unwrap();
        assert!(cache.get_active_window(td.path(), cid).is_empty());
        assert!(cache.get_step_types(td.path(), cid).is_empty());
    }
}
