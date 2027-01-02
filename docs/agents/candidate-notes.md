# 候補に添える説明と×

行の右の `span.note`・`span.width` と、記憶を消す×の扱いです。見た目と一覧の操作は [candidate-window.md](candidate-window.md) にあります。

## 説明

- 校正支援が足した候補（「ら抜きの訂正」など）と、打ち間違いの補正で先頭に置いた候補（「打ち間違いの補正」。2 番目なら付けない）には `span.note` で説明を添える。server が `Suggestion.note`（文節変換では `EditClausesResponse.notes`）で返し、client が `SetCandidateRequest.notes` で渡す。ui は判定せず、文字列を `textContent` で出すだけにする。
- `span.width`（`widthLabel`）は、英字・数字・記号を含む候補すべてに「(半角)」「(全角)」「(全角・半角)」を出す。「、。「」・」と全角空白は全角しか打たないので、それだけの候補のときに限る（文の候補すべてに「(全角)」が付かないように）。
- 語釈・学習済みの×と同じ行に並ぶので、`span.note` と `span.width` は隣り合うとき `margin-left` を詰める。

## 記憶の消去

- 消した結果（`shared::forget_note`）も `span.note` に出す。Delete キーも×も client が server に頼み、`notes` を書き換えて一覧を送り直す。×は幅を常に取り（出したときに窓の右端が切れないように）、指したときだけ出るので、説明が無いとキーで消えたことが分からない。
- 忘れた後に変換し直しても出ない候補は、server（`remove_forgotten`）と client の両方の一覧から外す。添字がずれないよう、一覧を外せる client だけが `ForgetCandidateRequest.remove` を付ける。先頭を外すときは、それを直した校正の候補も続けて外すので、外した件数（`removed`）で合わせる。
- 忘れた候補を同じ入力で確定しても、覚え直さない（`Engine.forgotten`）。文節に分けて確定しても、その候補の一部なら覚えない。更新前から開いているアプリの client は、忘れた候補を一覧から外せず、そのまま確定するため。
- ×は ui が `SetCandidateRequest.forget` の窓へ `PostMessage` で知らせる（番号は一覧の文字列から作り、古い一覧のものは client が捨てる）。知らせる先が無い（更新前から開いているアプリ）か送れないときだけ、ui が server に直接頼んで `finishForget` で書き、一覧からは外さない。client が 4 秒たっても一覧を送り直さなければ、消せなかったと書いて×を戻す。
