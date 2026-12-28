import { useId } from "react";
import { useLocation } from "react-router";
import { Slot } from "@radix-ui/react-slot";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { MENU } from "@/lib/menu";
import { cn, focusMain } from "@/lib/utils";

/** 1 ページの枠。見出しとアイコンは、左の一覧（MENU）の項目から取る。 */
export function Page({ note, children }: { note?: string; children: React.ReactNode }) {
    const { pathname } = useLocation();
    const item = MENU.find((entry) => entry.url === pathname);
    return (
        <div className="space-y-6">
            <header className="space-y-1">
                <div className="flex items-center gap-2.5">
                    {item && <item.icon aria-hidden className="size-6 flex-none" />}
                    <h1 className="text-xl font-bold text-foreground">{item?.title}</h1>
                </div>
                {note && <p className="text-xs text-muted-foreground">{note}</p>}
            </header>
            {children}
        </div>
    );
}

/** 見出しのあるまとまり。`note` は見出しの下の補足、`actions` は、見出しの右に並べる操作。 */
export function Section({
    title,
    note,
    actions,
    children,
}: {
    title: string;
    note?: string;
    actions?: React.ReactNode;
    children: React.ReactNode;
}) {
    return (
        <section className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="space-y-0.5">
                    <h2 className="text-sm font-bold text-foreground">{title}</h2>
                    {note && <p className="text-xs text-muted-foreground">{note}</p>}
                </div>
                {actions}
            </div>
            {children}
        </section>
    );
}

/** 設定のまとまりを囲む面。余白と中の並べ方は className で足す。 */
export function Card({ asChild = false, className, ...props }: React.ComponentProps<"div"> & { asChild?: boolean }) {
    const Comp = asChild ? Slot : "div";
    return <Comp className={cn("rounded-xl border bg-card", className)} {...props} />;
}

/** SettingRow と SubRow を並べる面。行の間に区切り線を引く。 */
export function SettingCard({ className, ...props }: React.ComponentProps<"div">) {
    return <Card className={cn("divide-y", className)} {...props} />;
}

/** SettingCard の中で SettingRow の下に続く行。左端を見出しの文字にそろえる（p-4 + アイコン 24px + gap-4）。 */
export function SubRow({ className, ...props }: React.ComponentProps<"div">) {
    return <div className={cn("py-3 pl-14 pr-4", className)} {...props} />;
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
        // 狭い窓では、見出しを 1 文字ずつに潰さないで操作を下の行へ送る
        <div className={cn("flex flex-wrap items-center gap-4 p-4", className)}>
            {icon}
            <div className="min-w-32 flex-1 space-y-1">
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

/** 操作がスイッチの SettingRow。 */
export function SwitchRow({
    checked,
    onCheckedChange,
    disabled,
    ...row
}: {
    icon?: React.ReactNode;
    title: string;
    description?: React.ReactNode;
    checked: boolean;
    onCheckedChange: (value: boolean) => void;
    disabled?: boolean;
}) {
    return (
        <SettingRow {...row}>
            {(label) => <Switch {...label} checked={checked} disabled={disabled} onCheckedChange={onCheckedChange} />}
        </SettingRow>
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
        <Card role="alert" className="space-y-3 p-4">
            <p className="text-sm font-medium">{what}を読み込めませんでした</p>
            <p className="text-xs text-muted-foreground [overflow-wrap:anywhere]">
                原因: {error}
                <br />
                再読み込みしても直らないときは、設定アプリを開き直してください。
            </p>
            <Button
                onClick={() => {
                    // この欄は「読み込み中」に替わって消える
                    focusMain();
                    reload();
                }}
            >
                再読み込み
            </Button>
        </Card>
    );
}
