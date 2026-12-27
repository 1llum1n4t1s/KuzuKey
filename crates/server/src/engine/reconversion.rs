//! 確定した文字列の再変換。

use super::*;
use crate::reading::Segment;

impl Engine {
    /// 入力中の状態を消し、`segments` の読みを打った状態にして、`segments` どおりに区切った
    /// 文節変換を始める。各文節の 0 番目の候補は元の表記で、そのまま確定しても学習しない。
    /// `segments` が空なら、何も入力していない状態にして空の応答を返す。
    pub fn reconvert(&mut self, segments: &[Segment]) -> proto::EditClausesResponse {
        self.clear_text();
        // 文書の別の場所の文字列なので、直前に確定した語とつなげて覚えない
        self.stop_composition();
        if segments.is_empty() {
            return proto::EditClausesResponse::default();
        }
        let reading: String = segments
            .iter()
            .map(|segment| segment.reading.as_str())
            .collect();
        self.composing_text
            .insert_str_at_cursor_position(&reading, &InputStyle::Direct);
        // 取り消して読みの入力に戻るときの表示（CANCEL の応答と同じ形）
        let single = std::mem::replace(&mut self.zenzai_inference_limit, WHOLE_INFERENCE_LIMIT);
        let composing_text = self.convert();
        self.zenzai_inference_limit = single;
        let units = segments
            .iter()
            .map(|segment| {
                let original = Choice {
                    text: segment.text.clone(),
                    candidate: None,
                    literal: true,
                    note: "",
                };
                Unit::new(segment.reading.clone(), Some(original))
            })
            .collect();
        let mut clauses = ClauseConversion {
            units,
            focus: 0,
            origin: None,
        };
        self.mark_origin(&mut clauses, Kind::Reconversion, None);
        let mut response = self.clause_response(clauses);
        response.composing_text = Some(composing_text);
        response
    }
}
