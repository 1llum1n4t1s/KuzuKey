import {
    ArrowRightLeft,
    BookMarked,
    GraduationCap,
    Info,
    Keyboard,
    Languages,
    Palette,
    TextCursorInput,
    type LucideIcon,
} from "lucide-react";

export type MenuItem = { title: string; url: string; icon: LucideIcon };

export const SETTINGS_MENU: MenuItem[] = [
    { title: "入力", url: "/", icon: TextCursorInput },
    { title: "変換", url: "/conversion", icon: ArrowRightLeft },
    { title: "学習", url: "/learning", icon: GraduationCap },
    { title: "言い換え・翻訳", url: "/rewrite", icon: Languages },
    { title: "キー設定", url: "/keys", icon: Keyboard },
    { title: "ユーザー辞書", url: "/dictionary", icon: BookMarked },
    { title: "外観", url: "/appearance", icon: Palette },
];

export const PRODUCT_MENU: MenuItem[] = [{ title: "バージョン", url: "/about", icon: Info }];

export const MENU = [...SETTINGS_MENU, ...PRODUCT_MENU];
