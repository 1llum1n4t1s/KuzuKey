// 設定画面の項目。左の一覧と、各ページの見出しで同じアイコンを使う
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

/** 設定の項目。使う順に並べる。先頭の `/` は、ページの指定なしで開いたときの画面。 */
export const SETTINGS_MENU: MenuItem[] = [
    { title: "入力", url: "/", icon: TextCursorInput },
    { title: "変換", url: "/conversion", icon: ArrowRightLeft },
    { title: "学習", url: "/learning", icon: GraduationCap },
    { title: "言い換え・翻訳", url: "/rewrite", icon: Languages },
    { title: "キー設定", url: "/keys", icon: Keyboard },
    { title: "ユーザー辞書", url: "/dictionary", icon: BookMarked },
    { title: "外観", url: "/appearance", icon: Palette },
];

/** 製品の項目。左の一覧の下端に、設定とは分けて置く。 */
export const PRODUCT_MENU: MenuItem[] = [{ title: "バージョン", url: "/about", icon: Info }];

export const MENU = [...SETTINGS_MENU, ...PRODUCT_MENU];
