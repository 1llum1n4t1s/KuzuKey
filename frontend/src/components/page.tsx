import { useId } from "react";
import { useLocation } from "react-router";
import { Button } from "@/components/ui/button";
import { MENU } from "@/lib/menu";
import { cn } from "@/lib/utils";

export function Page({ title, note, children }: { title: string; note?: string; children: React.ReactNode }) {
    const { pathname } = useLocation();
    const icon = MENU.find((item) => item.url === pathname)?.icon;
    return (
        <div className="space-y-4">
            <header className="space-y-1">
                <div className="flex items-center gap-2.5">
                    {icon && <img src={icon} alt="" className="size-6" />}
                    <h1 className="text-xl font-bold text-foreground">{title}</h1>
                </div>
                {note && <p className="text-xs text-muted-foreground">{note}</p>}
            </header>
            {children}
        </div>
    );
}

export function Section({ title, children }: { title: string; children: React.ReactNode }) {
    return (
        <section className="space-y-2">
            <h2 className="text-sm font-bold text-foreground">{title}</h2>
            {children}
        </section>
    );
}

export type LabelProps = { "aria-labelledby": string; "aria-describedby": string | undefined };

/** 見出し・説明・操作の 1 行。操作には、見出しと説明を名前として渡す。 */
export function SettingRow({
    icon,
    title,
    description,
    className,
    children,
}: {
    icon?: React.ReactNode;
    title: string;
    description?: React.ReactNode;
    className?: string;
    children: (label: LabelProps) => React.ReactNode;
}) {
    const id = useId();
    const titleId = `${id}-title`;
    const descriptionId = `${id}-description`;
    return (
        <div className={cn("flex items-center gap-4 p-4", className)}>
            {icon}
            <div className="min-w-0 flex-1 space-y-1">
                <p id={titleId} className="text-sm font-medium leading-none">
                    {title}
                </p>
                {description && (
                    <p id={descriptionId} className="text-xs text-muted-foreground">
                        {description}
                    </p>
                )}
            </div>
            {children({
                "aria-labelledby": titleId,
                "aria-describedby": description ? descriptionId : undefined,
            })}
        </div>
    );
}

/** 読み込み中と、読み込みの失敗。読み込めるまで、操作は出さない。 */
export function LoadState({ what, error, reload }: { what: string; error: string | null; reload: () => void }) {
    if (error === null) {
        return (
            <p role="status" className="text-sm text-muted-foreground">
                読み込み中…
            </p>
        );
    }
    return (
        <div role="alert" className="space-y-3 rounded-xl border bg-card p-4">
            <p className="text-sm font-medium">{what}を読み込めませんでした</p>
            <p className="text-xs text-muted-foreground [overflow-wrap:anywhere]">
                原因: {error}
                <br />
                再読み込みしても直らないときは、設定アプリを開き直してください。
            </p>
            <Button onClick={reload}>再読み込み</Button>
        </div>
    );
}
