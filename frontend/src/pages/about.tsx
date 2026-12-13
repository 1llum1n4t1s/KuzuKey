import { ExternalLink } from "lucide-react";
import { Button } from "@/components/ui/button";

export const About = () => {
    return (
        <div className="space-y-8">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">このソフトについて</h1>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <ExternalLink />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">
                            GitHub
                        </p>
                        <p className="text-xs text-muted-foreground">
                            KuzuKey のリポジトリで、最新情報の確認や不具合の報告ができます
                        </p>
                    </div>
                    <Button variant="secondary">
                        <a href="https://github.com/1llum1n4t1s/KuzuKey" target="_blank" rel="noopener noreferrer">
                            開く
                        </a>
                    </Button>
                </div>
            </section>
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">ライセンス表記</h1>
                <div className="space-y-2 rounded-xl border bg-card p-4 text-xs text-muted-foreground">
                    <p>
                        Zenzai のモデル: <a className="underline" href="https://huggingface.co/Miwa-Keita/zenz-v3-small-gguf" target="_blank" rel="noopener noreferrer">Miwa-Keita/zenz-v3-small-gguf</a>（<a className="underline" href="https://creativecommons.org/licenses/by-sa/4.0/legalcode.ja" target="_blank" rel="noopener noreferrer">CC BY-SA 4.0</a>）。ku-nlp の <a className="underline" href="https://huggingface.co/ku-nlp/gpt2-small-japanese-char" target="_blank" rel="noopener noreferrer">gpt2-small-japanese-char</a>（CC BY-SA 4.0）のトークナイザーデータも使っています。
                    </p>
                    <p>
                        変換エンジンは <a className="underline" href="https://github.com/azooKey/AzooKeyKanaKanjiConverter" target="_blank" rel="noopener noreferrer">AzooKeyKanaKanjiConverter</a>（MIT）、推論は <a className="underline" href="https://github.com/ggml-org/llama.cpp" target="_blank" rel="noopener noreferrer">llama.cpp</a>（MIT）を使っています。MIT License の全文はインストール先の NOTICE.md にあります。
                    </p>
                    <p>
                        既定のフォント: <a className="underline" href="https://github.com/IBM/plex" target="_blank" rel="noopener noreferrer">IBM Plex Sans JP</a>（<a className="underline" href="https://openfontlicense.org/open-font-license-official-text/" target="_blank" rel="noopener noreferrer">SIL Open Font License 1.1</a>、Copyright © 2017 IBM Corp.）。ライセンス全文はインストール先の fonts フォルダーの OFL.txt にあります。
                    </p>
                </div>
            </section>
        </div>
    )
}