//! 同期の中身（純粋な計算）。ファイルにも時計にも触れない。
//!
//! 語は（読み, 語句, 品詞）で見分け、値はコメントと「削除された印（墓石）」。端末ごとの時計（HLC）の
//! 刻印（`Stamp`）が大きい記録が勝つ。合成は可換・冪等・結合的で、どの順に取り込んでも同じ状態になる。

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use shared::user_dictionary::{UserDictionary, UserWord, MAX_ENTRIES};

use crate::format::{MAX_STAMP_AT, MAX_STAMP_SEQ};

/// 残す墓石の上限。超えたら刻印の古いものから落とす。
pub const MAX_TOMBSTONES: usize = 100_000;

/// これより先の時刻（西暦 2200 年）の刻印には、時計を合わせない。端末の時計の狂いではなく壊れた値とみなす
/// （合わせると、この PC の刻印も使えない値になる）。iPhone 版の `maxObserved` と同じ。
pub(crate) const MAX_OBSERVED_AT: u64 = 7_258_118_400_000;

/// 語の同一性。同じ（読み, 語句, 品詞）は同じ語。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub reading: String,
    pub word: String,
    pub pos: String,
}

impl Key {
    pub fn of(word: &UserWord) -> Key {
        Key {
            reading: word.reading.clone(),
            word: word.word.clone(),
            pos: word.pos.clone(),
        }
    }
}

/// 記録の新しさ。（時刻のミリ秒, 同じ時刻の中の連番, 書いた端末）の辞書順で比べる。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Stamp {
    pub at: u64,
    pub seq: u32,
    pub by: String,
}

/// 1 語の値。墓石（`deleted`）のコメントは常に空。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub comment: String,
    pub deleted: bool,
    pub stamp: Stamp,
}

impl Entry {
    /// 合成で勝つか。刻印が同じ（端末 ID の衝突など）ときも、内容で決めて順序によらないようにする。
    fn beats(&self, other: &Entry) -> bool {
        (&self.stamp, self.deleted, &self.comment) > (&other.stamp, other.deleted, &other.comment)
    }
}

/// 端末ファイルの 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub key: Key,
    pub entry: Entry,
}

/// 端末ごとの時計（HLC）。見た最大の刻印を持ち、新しい刻印はそれより必ず大きい。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Clock {
    pub at: u64,
    pub seq: u32,
}

impl Clock {
    /// 他の端末の記録を見たら、時計を見た最大まで進める。未来の刻印も受け入れるが、西暦 2200 年より先の
    /// 時刻には合わせない。
    pub fn observe(&mut self, stamp: &Stamp) {
        if stamp.at <= MAX_OBSERVED_AT && (stamp.at, stamp.seq) > (self.at, self.seq) {
            self.at = stamp.at;
            self.seq = stamp.seq;
        }
    }

    /// 新しい刻印。時刻は `now` と時計の大きいほうで、同じ時刻なら連番を 1 つ進める
    /// （PC の時計が戻っても、前の刻印より大きくなる）。連番が上限なら、次の時刻の 0 にする。
    pub fn next(&mut self, now: u64, by: &str) -> Stamp {
        if now > self.at {
            (self.at, self.seq) = (now, 0);
        } else if self.seq < MAX_STAMP_SEQ {
            self.seq += 1;
        } else {
            (self.at, self.seq) = (self.at.saturating_add(1), 0);
        }
        Stamp {
            at: self.at,
            seq: self.seq,
            by: by.to_string(),
        }
    }
}

/// 編集できなかった理由。画面にそのまま出せる文を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// 消す・更新する語が、辞書に無い。
    NotRegistered,
    /// 足す語が、すでにある。
    AlreadyRegistered,
    /// 登録できる数の上限。
    LimitReached,
}

impl fmt::Display for EditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NotRegistered => formatter.write_str("その単語は登録されていません"),
            EditError::AlreadyRegistered => formatter.write_str("すでに登録されています"),
            EditError::LimitReached => {
                write!(formatter, "登録できるのは {MAX_ENTRIES} 語までです")
            }
        }
    }
}

impl std::error::Error for EditError {}

/// 語を足した結果の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AddSummary {
    pub added: usize,
    pub already_registered: usize,
    pub over_limit: usize,
}

/// 同期の状態。全部の記録（生きている語と墓石）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    entries: BTreeMap<Key, Entry>,
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        self.entries.get(key)
    }

    pub fn is_live(&self, key: &Key) -> bool {
        self.entries.get(key).is_some_and(|entry| !entry.deleted)
    }

    pub fn live_count(&self) -> usize {
        self.entries.values().filter(|entry| !entry.deleted).count()
    }

    /// 1 件を取り込む。状態が変わったら true。
    pub fn merge_record(&mut self, key: Key, mut entry: Entry) -> bool {
        if entry.deleted {
            entry.comment.clear();
        }
        match self.entries.get(&key) {
            Some(current) if !entry.beats(current) => false,
            _ => {
                self.entries.insert(key, entry);
                true
            }
        }
    }

    /// 別の状態を合成する。状態が変わったら true。
    pub fn merge(&mut self, other: &State) -> bool {
        let mut changed = false;
        for (key, entry) in &other.entries {
            changed |= self.merge_record(key.clone(), entry.clone());
        }
        changed
    }

    pub fn from_records(records: impl IntoIterator<Item = Record>) -> Self {
        let mut state = State::new();
        for record in records {
            state.merge_record(record.key, record.entry);
        }
        state
    }

    /// 同一性キーの順の記録。同じ状態なら同じ並びになる。
    pub fn records(&self) -> Vec<Record> {
        self.entries
            .iter()
            .map(|(key, entry)| Record {
                key: key.clone(),
                entry: entry.clone(),
            })
            .collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &Entry)> {
        self.entries.iter()
    }

    /// いちばん新しい刻印。
    pub fn max_stamp(&self) -> Option<&Stamp> {
        self.entries.values().map(|entry| &entry.stamp).max()
    }

    /// 墓石が `max` を超えていたら、刻印の古いものから落とす。落とした数を返す。
    pub fn prune_tombstones(&mut self, max: usize) -> usize {
        let mut tombstones: Vec<(&Stamp, &Key)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.deleted)
            .map(|(key, entry)| (&entry.stamp, key))
            .collect();
        if tombstones.len() <= max {
            return 0;
        }
        tombstones.sort();
        let excess = tombstones.len() - max;
        let doomed: Vec<Key> = tombstones
            .into_iter()
            .take(excess)
            .map(|(_, key)| key.clone())
            .collect();
        for key in &doomed {
            self.entries.remove(key);
        }
        doomed.len()
    }

    /// この PC の編集の刻印。今の記録より新しくして、時計を合わせなかった先すぎる時刻の記録も上書きできる
    /// ようにする。受理できる上限に達した記録は、上書きしない。
    fn stamp_for(&self, clock: &mut Clock, device: &str, now: u64, key: &Key) -> Stamp {
        let stamp = clock.next(now, device);
        let Some(old) = self.entries.get(key).map(|entry| &entry.stamp) else {
            return stamp;
        };
        if *old <= stamp {
            return stamp;
        }
        let raised = Clock {
            at: old.at,
            seq: old.seq,
        }
        .next(0, device);
        if raised.at <= MAX_STAMP_AT {
            raised
        } else {
            stamp
        }
    }

    /// この PC の編集として、語を生きた状態にする（コメントの更新も）。
    fn put(&mut self, clock: &mut Clock, device: &str, now: u64, key: Key, comment: &str) {
        let stamp = self.stamp_for(clock, device, now, &key);
        self.merge_record(
            key,
            Entry {
                comment: comment.to_string(),
                deleted: false,
                stamp,
            },
        );
    }

    fn delete(&mut self, clock: &mut Clock, device: &str, now: u64, key: Key) {
        let stamp = self.stamp_for(clock, device, now, &key);
        self.merge_record(
            key,
            Entry {
                comment: String::new(),
                deleted: true,
                stamp,
            },
        );
    }

    /// 1 つの操作として、`remove` の語を消し、`add` の語を足す（更新は両方）。
    /// 読み・語句・品詞が変わる更新は、古いキーの墓石と新しいキーの追加（連続した刻印）になる。
    /// 語は整えてあること。変わったら true。
    ///
    /// # Errors
    /// 消す語が無い・足す語がすでにある・上限を超えるとき。何も変えない。
    pub fn edit(
        &mut self,
        clock: &mut Clock,
        device: &str,
        now: u64,
        remove: Option<&UserWord>,
        add: Option<&UserWord>,
    ) -> Result<bool, EditError> {
        let remove_key = remove.map(Key::of);
        let add_key = add.map(Key::of);
        if let Some(key) = &remove_key {
            if !self.is_live(key) {
                return Err(EditError::NotRegistered);
            }
        }
        let same_key = remove_key.is_some() && remove_key == add_key;
        if let Some(key) = &add_key {
            if !same_key && self.is_live(key) {
                return Err(EditError::AlreadyRegistered);
            }
            if remove_key.is_none() && !self.is_live(key) && self.live_count() >= MAX_ENTRIES {
                return Err(EditError::LimitReached);
            }
        }
        if same_key {
            let (Some(key), Some(word)) = (add_key, add) else {
                return Ok(false);
            };
            if self
                .get(&key)
                .is_some_and(|entry| entry.comment == word.comment)
            {
                return Ok(false);
            }
            self.put(clock, device, now, key, &word.comment);
            return Ok(true);
        }
        let mut changed = false;
        if let Some(key) = remove_key {
            self.delete(clock, device, now, key);
            changed = true;
        }
        if let (Some(key), Some(word)) = (add_key, add) {
            self.put(clock, device, now, key, &word.comment);
            changed = true;
        }
        Ok(changed)
    }

    /// 語を足す。すでにある語と、上限を超える語は足さない。語は整えてあること。
    pub fn add_words(
        &mut self,
        clock: &mut Clock,
        device: &str,
        now: u64,
        words: &[UserWord],
    ) -> AddSummary {
        let mut summary = AddSummary::default();
        let mut live = self.live_count();
        for word in words {
            let key = Key::of(word);
            if self.is_live(&key) {
                summary.already_registered += 1;
            } else if live >= MAX_ENTRIES {
                summary.over_limit += 1;
            } else {
                self.put(clock, device, now, key, &word.comment);
                live += 1;
                summary.added += 1;
            }
        }
        summary
    }

    /// 食い違いの解消と初回合流。`words`（`user_dictionary.json` の語）のうち、状態で生きていない語を、
    /// この PC の追加として新しい刻印で足す。状態にだけある生きた語は残し、削除は推測しない。
    /// iPhone 版が連絡先などから流した語と同じ語があれば、iPhone 側で流すのをやめても消えないように、
    /// この PC の語として書き直す。
    /// 足した数を返す。
    pub fn reconcile(
        &mut self,
        clock: &mut Clock,
        device: &str,
        now: u64,
        words: &[UserWord],
    ) -> usize {
        let mut added = 0;
        for word in words {
            let key = Key::of(word);
            let is_own = self.get(&key).is_some_and(|entry| {
                !entry.deleted
                    && (!IMPORTED_COMMENTS.contains(&entry.comment.as_str())
                        || IMPORTED_COMMENTS.contains(&word.comment.as_str()))
            });
            // 流された語は、流した iPhone だけが足せる。ここで足すと、取り下げた語が戻る
            let is_stale =
                !self.is_live(&key) && IMPORTED_COMMENTS.contains(&word.comment.as_str());
            if !is_own && !is_stale {
                self.put(clock, device, now, key, &word.comment);
                added += 1;
            }
        }
        added
    }

    /// 生きている語から、`user_dictionary.json` の形の辞書を作り直す。キーの順で、整えて上限までにする。
    pub fn rebuild(&self) -> UserDictionary {
        UserDictionary {
            entries: self
                .entries
                .iter()
                .filter(|(_, entry)| !entry.deleted)
                .map(|(key, entry)| UserWord {
                    reading: key.reading.clone(),
                    word: key.word.clone(),
                    pos: key.pos.clone(),
                    comment: entry.comment.clone(),
                })
                .collect(),
        }
        .sanitized()
    }
}

/// iPhone 版が、連絡先と iOS のユーザ辞書から流した語に付けるコメント
/// （iPhone 版の `DictionarySyncSource.comment` と同じ文字列）。
const IMPORTED_COMMENTS: [&str; 2] = ["連絡先から同期", "iOSのユーザ辞書から同期"];

/// 利用者がこの PC で足した語にする。流された語の印を外し、iPhone 側でやめても消えないようにする。
pub(crate) fn owned(mut word: UserWord) -> UserWord {
    if IMPORTED_COMMENTS.contains(&word.comment.as_str()) {
        word.comment.clear();
    }
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccc";

    fn word(reading: &str, word: &str, pos: &str, comment: &str) -> UserWord {
        UserWord {
            reading: reading.into(),
            word: word.into(),
            pos: pos.into(),
            comment: comment.into(),
        }
    }

    fn stamp(at: u64, seq: u32, by: &str) -> Stamp {
        Stamp {
            at,
            seq,
            by: by.into(),
        }
    }

    fn live(comment: &str, stamp: Stamp) -> Entry {
        Entry {
            comment: comment.into(),
            deleted: false,
            stamp,
        }
    }

    fn dead(stamp: Stamp) -> Entry {
        Entry {
            comment: String::new(),
            deleted: true,
            stamp,
        }
    }

    fn key(reading: &str, word: &str, pos: &str) -> Key {
        Key {
            reading: reading.into(),
            word: word.into(),
            pos: pos.into(),
        }
    }

    fn merged(parts: &[&State]) -> State {
        let mut state = State::new();
        for part in parts {
            state.merge(part);
        }
        state
    }

    /// 3 台がそれぞれ違う編集をした状態。同じ語への編集（コメントの競合・削除と更新）を含む。
    fn three_devices() -> (State, State, State) {
        let mut a = State::new();
        let mut clock_a = Clock::default();
        a.add_words(
            &mut clock_a,
            A,
            100,
            &[word("あ", "亜", "noun", "a"), word("い", "伊", "noun", "")],
        );
        let mut b = a.clone();
        let mut clock_b = Clock::default();
        clock_b.observe(&stamp(100, 1, A));
        b.edit(
            &mut clock_b,
            B,
            200,
            Some(&word("あ", "亜", "noun", "a")),
            Some(&word("あ", "亜", "noun", "b")),
        )
        .unwrap();
        b.edit(
            &mut clock_b,
            B,
            210,
            Some(&word("い", "伊", "noun", "")),
            None,
        )
        .unwrap();
        let mut c = a.clone();
        let mut clock_c = Clock::default();
        clock_c.observe(&stamp(100, 1, A));
        c.edit(
            &mut clock_c,
            C,
            200,
            Some(&word("あ", "亜", "noun", "a")),
            Some(&word("あ", "亜", "noun", "c")),
        )
        .unwrap();
        c.add_words(&mut clock_c, C, 300, &[word("う", "宇", "noun", "")]);
        (a, b, c)
    }

    #[test]
    fn merging_is_commutative_idempotent_and_associative() {
        let (a, b, c) = three_devices();
        let expected = merged(&[&a, &b, &c]);
        for order in [[&a, &b, &c], [&c, &b, &a], [&b, &a, &c], [&c, &a, &b]] {
            assert_eq!(merged(&order), expected);
        }
        // 冪等
        let mut again = expected.clone();
        assert!(!again.merge(&a));
        assert!(!again.merge(&expected));
        assert_eq!(again, expected);
        // 結合的: (a+b)+c と a+(b+c)
        assert_eq!(
            merged(&[&merged(&[&a, &b]), &c]),
            merged(&[&a, &merged(&[&b, &c])])
        );
        // 競合したコメントは、刻印の大きい（同じ時刻なら端末 ID の大きい）C が勝つ。削除は更新より新しい
        let state = expected;
        assert_eq!(state.get(&key("あ", "亜", "noun")).unwrap().comment, "c");
        assert!(!state.is_live(&key("い", "伊", "noun")));
        assert!(state.is_live(&key("う", "宇", "noun")));
    }

    #[test]
    fn larger_stamp_wins_and_ties_are_decided_by_content() {
        let k = key("あ", "亜", "noun");
        // 刻印の比べ方: 時刻、連番、端末の順
        assert!(stamp(2, 0, A) > stamp(1, 9, C));
        assert!(stamp(1, 1, A) > stamp(1, 0, C));
        assert!(stamp(1, 0, B) > stamp(1, 0, A));
        let mut state = State::new();
        assert!(state.merge_record(k.clone(), live("x", stamp(5, 0, A))));
        // 古い刻印は負ける
        assert!(!state.merge_record(k.clone(), live("old", stamp(4, 9, C))));
        assert_eq!(state.get(&k).unwrap().comment, "x");
        // 同じ刻印で中身が違うときも、どちらから取り込んでも同じになる（墓石、コメントの大きいほうが勝つ）
        let mut one = State::new();
        one.merge_record(k.clone(), live("p", stamp(5, 0, A)));
        one.merge_record(k.clone(), live("q", stamp(5, 0, A)));
        one.merge_record(k.clone(), dead(stamp(5, 0, A)));
        let mut two = State::new();
        two.merge_record(k.clone(), dead(stamp(5, 0, A)));
        two.merge_record(k.clone(), live("q", stamp(5, 0, A)));
        two.merge_record(k.clone(), live("p", stamp(5, 0, A)));
        assert_eq!(one, two);
        assert!(!one.is_live(&k));
        // 墓石のコメントは空
        assert_eq!(one.get(&k).unwrap().comment, "");
    }

    #[test]
    fn changing_part_of_speech_while_another_pc_edits_the_comment_keeps_the_word() {
        let mut base = State::new();
        let mut clock = Clock::default();
        base.add_words(&mut clock, A, 100, &[word("あ", "亜", "noun", "")]);
        // 甲: 品詞を変える（古いキーの墓石と新しいキーの追加）
        let mut left = base.clone();
        let mut left_clock = clock;
        left.edit(
            &mut left_clock,
            A,
            200,
            Some(&word("あ", "亜", "noun", "")),
            Some(&word("あ", "亜", "proper-noun", "")),
        )
        .unwrap();
        // 乙: 同じ語のコメントだけを変える
        for comment_time in [150, 250] {
            let mut right = base.clone();
            let mut right_clock = clock;
            right
                .edit(
                    &mut right_clock,
                    B,
                    comment_time,
                    Some(&word("あ", "亜", "noun", "")),
                    Some(&word("あ", "亜", "noun", "メモ")),
                )
                .unwrap();
            let state = merged(&[&left, &right]);
            assert_eq!(state, merged(&[&right, &left]));
            let words = state.rebuild().entries;
            assert!(
                words.iter().any(|w| w.pos == "proper-noun"),
                "新しい品詞の語は残る: {words:?}"
            );
            assert!(!words.is_empty());
        }
    }

    #[test]
    fn key_change_is_a_tombstone_and_an_add_with_consecutive_stamps() {
        let mut state = State::new();
        let mut clock = Clock::default();
        state.add_words(&mut clock, A, 100, &[word("あ", "亜", "noun", "メモ")]);
        state
            .edit(
                &mut clock,
                A,
                100,
                Some(&word("あ", "亜", "noun", "メモ")),
                Some(&word("あ", "亜", "person", "メモ")),
            )
            .unwrap();
        let old = state.get(&key("あ", "亜", "noun")).unwrap();
        let new = state.get(&key("あ", "亜", "person")).unwrap();
        assert!(old.deleted && !new.deleted);
        assert_eq!((old.stamp.at, old.stamp.seq), (100, 1));
        assert_eq!((new.stamp.at, new.stamp.seq), (100, 2));
    }

    #[test]
    fn a_full_sequence_moves_to_the_next_millisecond() {
        let mut clock = Clock {
            at: 5,
            seq: MAX_STAMP_SEQ,
        };
        let next = clock.next(1, A);
        assert_eq!((next.at, next.seq), (6, 0));
    }

    #[test]
    fn the_clock_does_not_follow_a_broken_time() {
        let mut clock = Clock::default();
        clock.observe(&stamp(MAX_OBSERVED_AT + 1, 0, B));
        assert_eq!(clock, Clock::default());
        clock.observe(&stamp(MAX_OBSERVED_AT, 0, B));
        assert_eq!(clock.at, MAX_OBSERVED_AT);
    }

    #[test]
    fn edits_overwrite_a_record_newer_than_the_clock() {
        let target = key("あ", "亜", "noun");
        let far = MAX_OBSERVED_AT + 1;
        let mut state = State::new();
        state.merge_record(target.clone(), live("", stamp(far, 3, B)));
        let mut clock = Clock::default();
        let remove = word("あ", "亜", "noun", "");
        state.edit(&mut clock, A, 100, Some(&remove), None).unwrap();
        let entry = state.get(&target).unwrap();
        assert!(entry.deleted);
        assert_eq!(entry.stamp, stamp(far, 4, A));
        // 足し直し（put）も同じ
        state.add_words(&mut clock, A, 100, std::slice::from_ref(&remove));
        assert!(state.is_live(&target));
        assert_eq!(state.get(&target).unwrap().stamp, stamp(far, 5, A));
        // 受理できる上限の刻印は、超える刻印では上書きしない
        let top = live("上限", stamp(MAX_STAMP_AT, MAX_STAMP_SEQ, B));
        let mut state = State::new();
        state.merge_record(target.clone(), top.clone());
        state.edit(&mut clock, A, 100, Some(&remove), None).unwrap();
        assert_eq!(state.get(&target), Some(&top));
    }

    #[test]
    fn clock_never_goes_backwards_and_accepts_future_stamps() {
        let mut clock = Clock::default();
        let first = clock.next(1000, A);
        let same_millisecond = clock.next(1000, A);
        assert_eq!((first.at, first.seq), (1000, 0));
        assert_eq!((same_millisecond.at, same_millisecond.seq), (1000, 1));
        // PC の時計が戻っても、前の刻印より大きい
        let rolled_back = clock.next(500, A);
        assert!(rolled_back > same_millisecond);
        assert_eq!((rolled_back.at, rolled_back.seq), (1000, 2));
        // 時計が進めば、連番は 0 に戻る
        let later = clock.next(2000, A);
        assert_eq!((later.at, later.seq), (2000, 0));
        // 他の端末の未来の刻印を見たら、そこから先の刻印になる（捨てない）
        let future = stamp(5_000_000_000_000, 4, B);
        clock.observe(&future);
        let after_future = clock.next(3000, A);
        assert!(after_future > future);
        assert_eq!((after_future.at, after_future.seq), (5_000_000_000_000, 5));
        // 古い刻印を見ても戻らない
        clock.observe(&stamp(1, 0, C));
        assert_eq!(clock.at, 5_000_000_000_000);
        // 未来の刻印を取り込んだ語も、状態に残る
        let mut state = State::new();
        state.merge_record(key("あ", "亜", "noun"), live("", future.clone()));
        assert_eq!(state.max_stamp(), Some(&future));
    }

    #[test]
    fn rebuild_lists_live_words_in_key_order_and_sanitizes() {
        let mut state = State::new();
        state.merge_record(key("い", "伊", "noun"), live("い", stamp(1, 0, A)));
        state.merge_record(key("あ", "亜", "noun"), live("", stamp(1, 1, A)));
        state.merge_record(key("う", "宇", "noun"), dead(stamp(1, 2, A)));
        // 使えない語（読みがひらがなでない）は辞書に出ない
        state.merge_record(key("abc", "x", "noun"), live("", stamp(1, 3, A)));
        let dictionary = state.rebuild();
        let readings: Vec<_> = dictionary
            .entries
            .iter()
            .map(|w| w.reading.as_str())
            .collect();
        assert_eq!(readings, ["あ", "い"]);
        assert_eq!(dictionary.entries[1].comment, "い");
        assert_eq!(state.rebuild(), dictionary);
    }

    #[test]
    fn reconcile_adds_only_words_missing_from_the_state() {
        let mut state = State::new();
        let mut clock = Clock::default();
        state.add_words(
            &mut clock,
            A,
            100,
            &[
                word("あ", "亜", "noun", "状態"),
                word("い", "伊", "noun", ""),
            ],
        );
        state
            .edit(
                &mut clock,
                A,
                110,
                Some(&word("い", "伊", "noun", "")),
                None,
            )
            .unwrap();
        // user_dictionary.json: 「あ」は同じ語（コメントは状態が正）、「う」は JSON にだけある語、
        // 「い」は状態では削除済みの語（JSON を手で書き戻した）、「え」は状態にだけある生きた語
        state.add_words(&mut clock, A, 120, &[word("え", "衣", "noun", "")]);
        let json = [
            word("あ", "亜", "noun", "JSON"),
            word("う", "宇", "noun", "追加"),
            word("い", "伊", "noun", ""),
        ];
        let added = state.reconcile(&mut clock, B, 130, &json);
        assert_eq!(added, 2);
        let dictionary = state.rebuild();
        let found = |reading: &str| dictionary.entries.iter().find(|w| w.reading == reading);
        assert_eq!(found("あ").unwrap().comment, "状態");
        assert_eq!(found("う").unwrap().comment, "追加");
        assert!(
            found("い").is_some(),
            "削除済みでも、JSON にある語はこの PC の追加"
        );
        assert!(
            found("え").is_some(),
            "状態にだけある生きた語は残す。削除は推測しない"
        );
        // 足した語の刻印は、この PC のもの
        let entry = state.get(&key("う", "宇", "noun")).unwrap();
        assert_eq!(entry.stamp.by, B);
        // もう一度やっても変わらない
        assert_eq!(state.reconcile(&mut clock, B, 140, &json), 0);
    }

    #[test]
    fn reconcile_takes_over_words_imported_by_an_iphone() {
        for comment in IMPORTED_COMMENTS {
            let mut state = State::new();
            let imported = word("やまだ", "山田", "surname", comment);
            state.add_words(
                &mut Clock::default(),
                B,
                100,
                std::slice::from_ref(&imported),
            );
            let mut clock = Clock::default();
            // iPhone から届いただけの語は、そのまま
            assert_eq!(state.reconcile(&mut clock, A, 110, &[imported]), 0);
            // この PC で登録していた語は、この PC のものにする
            let own = word("やまだ", "山田", "surname", "");
            assert_eq!(
                state.reconcile(&mut clock, A, 120, std::slice::from_ref(&own)),
                1
            );
            let entry = state.get(&key("やまだ", "山田", "surname")).unwrap();
            assert_eq!((entry.comment.as_str(), entry.stamp.by.as_str()), ("", A));
            assert_eq!(state.reconcile(&mut clock, A, 130, &[own]), 0);

            // iPhone が取り下げた語は、辞書に残っていても足し直さない
            let imported = word("すずき", "鈴木", "surname", comment);
            let mut withdrawn = State::new();
            let mut remote_clock = Clock::default();
            withdrawn.add_words(&mut remote_clock, B, 1, std::slice::from_ref(&imported));
            withdrawn
                .edit(&mut remote_clock, B, 2, Some(&imported), None)
                .unwrap();
            assert_eq!(withdrawn.reconcile(&mut clock, A, 140, &[imported]), 0);
            assert_eq!(withdrawn.live_count(), 0);
        }
    }

    #[test]
    fn initial_join_starts_from_the_other_pcs_records() {
        // 他の PC の記録 R
        let mut remote = State::new();
        let mut remote_clock = Clock::default();
        remote.add_words(
            &mut remote_clock,
            B,
            100,
            &[
                word("あ", "亜", "noun", "R のコメント"),
                word("い", "伊", "noun", ""),
                word("え", "衣", "noun", ""),
            ],
        );
        remote
            .edit(
                &mut remote_clock,
                B,
                110,
                Some(&word("い", "伊", "noun", "")),
                None,
            )
            .unwrap();
        // この PC の語: R と同じ語（コメントが違う）・R に無い語・R で墓石の語
        let local = [
            word("あ", "亜", "noun", "この PC のコメント"),
            word("う", "宇", "noun", "新しい"),
            word("い", "伊", "noun", ""),
        ];
        let mut state = remote.clone();
        let mut clock = Clock::default();
        clock.observe(remote.max_stamp().unwrap());
        state.reconcile(&mut clock, A, 50, &local);
        let dictionary = state.rebuild();
        let comment = |reading: &str| {
            dictionary
                .entries
                .iter()
                .find(|w| w.reading == reading)
                .map(|w| w.comment.clone())
        };
        // R に同じ語が生きていれば R のまま
        assert_eq!(comment("あ").as_deref(), Some("R のコメント"));
        // R に無い語は追加
        assert_eq!(comment("う").as_deref(), Some("新しい"));
        // R で墓石の語は、この PC の語として新しい刻印で追加（PC の時計が古くても、墓石より後になる）
        assert_eq!(comment("い").as_deref(), Some(""));
        assert!(
            state.get(&key("い", "伊", "noun")).unwrap().stamp
                > remote.get(&key("い", "伊", "noun")).unwrap().stamp
        );
        // R だけにある語も辞書に入る
        assert_eq!(comment("え").as_deref(), Some(""));
        // この PC に語が無ければ、R の生きた語だけになる
        let mut empty = remote.clone();
        empty.reconcile(&mut Clock::default(), A, 1, &[]);
        assert_eq!(empty, remote);
    }

    #[test]
    fn edit_rejects_duplicates_and_missing_words_and_changes_nothing() {
        let mut state = State::new();
        let mut clock = Clock::default();
        state.add_words(
            &mut clock,
            A,
            100,
            &[word("あ", "亜", "noun", ""), word("い", "伊", "noun", "")],
        );
        let before = state.clone();
        let before_clock = clock;
        let existing = word("い", "伊", "noun", "");
        assert_eq!(
            state.edit(&mut clock, A, 200, None, Some(&existing)),
            Err(EditError::AlreadyRegistered)
        );
        assert_eq!(
            state.edit(
                &mut clock,
                A,
                200,
                Some(&word("う", "宇", "noun", "")),
                None
            ),
            Err(EditError::NotRegistered)
        );
        // 更新で、別の語と同じキーにはできない
        assert_eq!(
            state.edit(
                &mut clock,
                A,
                200,
                Some(&word("あ", "亜", "noun", "")),
                Some(&existing)
            ),
            Err(EditError::AlreadyRegistered)
        );
        assert_eq!((&state, clock), (&before, before_clock));
        assert_eq!(
            EditError::AlreadyRegistered.to_string(),
            "すでに登録されています"
        );
        // 同じ内容への更新は何も変えない
        assert_eq!(
            state.edit(&mut clock, A, 200, Some(&existing), Some(&existing)),
            Ok(false)
        );
        // コメントだけの更新は、同じキーの新しい記録
        state
            .edit(
                &mut clock,
                A,
                300,
                Some(&existing),
                Some(&word("い", "伊", "noun", "メモ")),
            )
            .unwrap();
        assert_eq!(state.get(&key("い", "伊", "noun")).unwrap().comment, "メモ");
        // 別のキーへの更新は、古い語が消えて新しい語が入る
        state
            .edit(
                &mut clock,
                A,
                400,
                Some(&word("あ", "亜", "noun", "")),
                Some(&word("あ", "阿", "noun", "")),
            )
            .unwrap();
        assert!(!state.is_live(&key("あ", "亜", "noun")));
        assert!(state.is_live(&key("あ", "阿", "noun")));
        // 墓石の語は、もう一度足せる
        state
            .edit(
                &mut clock,
                A,
                500,
                None,
                Some(&word("あ", "亜", "noun", "")),
            )
            .unwrap();
        assert!(state.is_live(&key("あ", "亜", "noun")));
    }

    #[test]
    fn add_words_counts_added_registered_and_over_limit() {
        let mut state = State::new();
        let mut clock = Clock::default();
        let summary = state.add_words(
            &mut clock,
            A,
            1,
            &[
                word("あ", "亜", "noun", ""),
                word("あ", "亜", "noun", "二度目"),
                word("い", "伊", "noun", ""),
            ],
        );
        assert_eq!(
            summary,
            AddSummary {
                added: 2,
                already_registered: 1,
                over_limit: 0
            }
        );
        assert_eq!(state.live_count(), 2);
    }

    #[test]
    fn oldest_tombstones_are_dropped_over_the_limit() {
        let mut state = State::new();
        for index in 0..5_u64 {
            state.merge_record(
                key("あ", &format!("語{index}"), "noun"),
                dead(stamp(10 + index, 0, A)),
            );
        }
        state.merge_record(key("い", "生", "noun"), live("", stamp(1, 0, A)));
        assert_eq!(state.prune_tombstones(10), 0);
        assert_eq!(state.prune_tombstones(3), 2);
        // 古い 2 つ（語0・語1）が落ちて、生きた語は残る
        assert!(state.get(&key("あ", "語0", "noun")).is_none());
        assert!(state.get(&key("あ", "語1", "noun")).is_none());
        assert!(state.get(&key("あ", "語2", "noun")).is_some());
        assert!(state.is_live(&key("い", "生", "noun")));
        assert_eq!(state.prune_tombstones(3), 0);
    }
}
