import { BookOpen, ExternalLink } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Page, Section } from "@/components/page";

const REPOSITORY = "https://github.com/1llum1n4t1s/KuzuKey";

const LINKS = [
    {
        icon: ExternalLink,
        title: "GitHub",
        description: "KuzuKey のリポジトリで、最新情報の確認や不具合の報告ができます",
        label: "リポジトリを開く",
        url: REPOSITORY,
    },
    {
        icon: BookOpen,
        title: "設定の説明",
        description: "各設定項目の意味と動作を、ブラウザーで読めます",
        label: "説明を開く",
        url: `${REPOSITORY}/blob/main/docs/settings.md`,
    },
];

export const About = () => {
    return (
        <Page title="KuzuKeyについて">
            <Section title="このソフトについて">
                <div className="divide-y rounded-xl border bg-card">
                    {LINKS.map((link) => (
                        <div key={link.url} className="flex items-center gap-4 p-4">
                            <link.icon />
                            <div className="flex-1 space-y-1">
                                <p className="text-sm font-medium leading-none">{link.title}</p>
                                <p className="text-xs text-muted-foreground">{link.description}</p>
                            </div>
                            <Button asChild variant="secondary">
                                <a href={link.url} target="_blank" rel="noopener noreferrer">
                                    {link.label}
                                </a>
                            </Button>
                        </div>
                    ))}
                </div>
            </Section>
            <Section title="ライセンス表記">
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
            </Section>
        </Page>
    );
};
