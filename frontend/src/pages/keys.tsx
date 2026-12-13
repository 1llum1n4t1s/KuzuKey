import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Keyboard, SquareStack } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";

type KeyConfig = {
    template: string;
    custom: boolean;
    muhenkan: string;
    henkan: string;
    ctrl_space: string;
    shift_space: string;
};

const DEFAULTS: KeyConfig = {
    template: "ms-ime",
    custom: false,
    muhenkan: "ime-off",
    henkan: "ime-on",
    ctrl_space: "none",
    shift_space: "other-width-space",
};

const TEMPLATES = [
    { value: "ms-ime", label: "Microsoft IME" },
    { value: "atok", label: "ATOK" },
];

const ON_OFF = [
    { value: "ime-toggle", label: "IME-オン/オフ" },
    { value: "ime-on", label: "IME-オン" },
    { value: "ime-off", label: "IME-オフ" },
    { value: "none", label: "なし" },
];

const ASSIGNMENTS: { key: "muhenkan" | "henkan" | "ctrl_space" | "shift_space"; label: string; options: { value: string; label: string }[] }[] = [
    { key: "muhenkan", label: "無変換キー", options: ON_OFF },
    { key: "henkan", label: "変換キー", options: ON_OFF },
    {
        key: "ctrl_space",
        label: "Ctrl + Space",
        options: [
            { value: "none", label: "なし" },
            { value: "ime-toggle", label: "IME-オン/オフ" },
        ],
    },
    {
        key: "shift_space",
        label: "Shift + Space",
        options: [
            { value: "other-width-space", label: "別幅スペース（全角）" },
            { value: "ime-toggle", label: "IME-オン/オフ" },
            { value: "none", label: "なし" },
        ],
    },
];

export const Keys = () => {
    const [keys, setKeys] = useState<KeyConfig>(DEFAULTS);
    const [loaded, setLoaded] = useState(false);

    useEffect(() => {
        invoke<any>("get_config")
            .then((data) => {
                setKeys({ ...DEFAULTS, ...data.keys });
                setLoaded(true);
            })
            .catch((error) => console.error("Failed to load config:", error));
    }, []);

    const save = async (change: Partial<KeyConfig>) => {
        setKeys((current) => ({ ...current, ...change }));
        try {
            const data = await invoke<any>("get_config");
            data.keys = { ...DEFAULTS, ...data.keys, ...change };
            await invoke("update_config", { newConfig: data });
        } catch (error) {
            console.error("Failed to save config:", error);
            toast("設定を保存できませんでした");
        }
    };

    return (
        <div className="space-y-8">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">キーテンプレート</h1>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <SquareStack />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">テンプレート</p>
                        <p className="text-xs text-muted-foreground">
                            入力中の編集と変換に使うキーを選びます
                        </p>
                    </div>
                    <Select value={keys.template} disabled={!loaded} onValueChange={(template) => save({ template })}>
                        <SelectTrigger className="w-64">
                            <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                            {TEMPLATES.map((t) => (
                                <SelectItem key={t.value} value={t.value}>
                                    {t.label}
                                </SelectItem>
                            ))}
                        </SelectContent>
                    </Select>
                </div>
            </section>
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">キーの割り当て</h1>
                <div className="rounded-xl border bg-card">
                    <div className="flex items-center space-x-4 p-4">
                        <Keyboard />
                        <div className="flex-1 space-y-1">
                            <p className="text-sm font-medium leading-none">各キーに機能を割り当てる</p>
                            <p className="text-xs text-muted-foreground">
                                変更は、数秒以内に反映されます
                            </p>
                        </div>
                        <Switch checked={keys.custom} disabled={!loaded} onCheckedChange={(custom) => save({ custom })} />
                    </div>
                    {ASSIGNMENTS.map((assignment) => (
                        <div key={assignment.key} className="flex items-center justify-between border-t py-3 pl-14 pr-4">
                            <p className="text-sm">{assignment.label}</p>
                            <Select
                                value={keys[assignment.key]}
                                disabled={!loaded || !keys.custom}
                                onValueChange={(value) => save({ [assignment.key]: value })}
                            >
                                <SelectTrigger className="w-64">
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    {assignment.options.map((o) => (
                                        <SelectItem key={o.value} value={o.value}>
                                            {o.label}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                        </div>
                    ))}
                </div>
            </section>
        </div>
    );
};
