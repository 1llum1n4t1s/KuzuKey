use super::*;
use crate::reading::Segment;

impl Engine {
    pub fn reconvert(&mut self, segments: &[Segment]) -> proto::EditClausesResponse {
        self.clear_text();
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
        let single = std::mem::replace(&mut self.zenzai_inference_limit, WHOLE_INFERENCE_LIMIT);
        self.ahead = segments
            .first()
            .filter(|_| self.has_model())
            .map(|segment| Ahead::for_clause(segment.reading.clone()));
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
        self.ahead = None;
        response.composing_text = Some(composing_text);
        response
    }
}
