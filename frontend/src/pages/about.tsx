import { ExternalLink } from "lucide-react";
import { Button } from "@/components/ui/button";

export const About = () => {
    return (
        <div className="space-y-8">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">このソフトについて</h1>
                <div className="flex items-center space-x-4 rounded-md border p-4">
                    <ExternalLink />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">
                            GitHub
                        </p>
                        <p className="text-xs text-muted-foreground">
                            Kuzukey のリポジトリで、最新情報の確認や不具合の報告ができます
                        </p>
                    </div>
                    <Button variant="secondary">
                        <a href="https://github.com/1llum1n4t1s/Kuzukey" target="_blank" rel="noopener noreferrer">
                            開く
                        </a>
                    </Button>
                </div>
            </section>
        </div>
    )
}