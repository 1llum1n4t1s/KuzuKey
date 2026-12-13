import { Bot, Settings, Megaphone, Palette, Keyboard, Languages, BookOpen } from "lucide-react"
import { NavLink } from "react-router"

import {
    Sidebar,
    SidebarContent,
    SidebarFooter,
    SidebarGroup,
    SidebarGroupContent,
    SidebarGroupLabel,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
} from "@/components/ui/sidebar"

// Menu items.
const contents = [
    {
        title: "全般",
        url: "/",
        icon: Settings,
    },
    {
        title: "変換",
        url: "/conversion",
        icon: Languages,
    },
    {
        title: "ユーザー辞書",
        url: "/dictionary",
        icon: BookOpen,
    },
    {
        title: "キー設定",
        url: "/keys",
        icon: Keyboard,
    },
    {
        title: "外観",
        url: "/appearance",
        icon: Palette,
    },
    {
        title: "Zenzai",
        url: "/zenzai",
        icon: Bot,
    },
]

// Footer items.
const footer = [
    {
        title: "KuzuKeyについて",
        url: "/about",
        icon: Megaphone,
    },
]

// NavLink は、表示中のページに aria-current="page" を付ける。画面は読み直さない
const menuItem = (item: (typeof contents)[number]) => (
    <SidebarMenuItem key={item.title}>
        <SidebarMenuButton asChild className="aria-[current=page]:bg-primary! aria-[current=page]:text-primary-foreground!">
            <NavLink to={item.url} end>
                <item.icon />
                <span>{item.title}</span>
            </NavLink>
        </SidebarMenuButton>
    </SidebarMenuItem>
)

export function AppSidebar() {
    return (
        <Sidebar>
            <SidebarContent>
                <SidebarGroup>
                    <SidebarGroupLabel>設定</SidebarGroupLabel>
                    <SidebarGroupContent>
                        <SidebarMenu>{contents.map(menuItem)}</SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarContent>
            <SidebarFooter>
                <SidebarGroup>
                    <SidebarGroupContent>
                        <SidebarMenu>{footer.map(menuItem)}</SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarFooter>
        </Sidebar>
    )
}
