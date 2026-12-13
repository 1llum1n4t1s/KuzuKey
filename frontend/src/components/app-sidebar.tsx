import { Bot, Settings, Megaphone, Palette, Keyboard, Languages, BookOpen } from "lucide-react"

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

export function AppSidebar() {
    let currentPath = window.location.pathname;

    return (
        <Sidebar>
            <SidebarContent>
                <SidebarGroup>
                    <SidebarGroupLabel>設定</SidebarGroupLabel>
                    <SidebarGroupContent>
                        <SidebarMenu>
                            {contents.map((item) => (
                                <SidebarMenuItem key={item.title} className={currentPath == item.url ? "[&>*]:bg-primary! [&>*]:text-primary-foreground!" : ""}>
                                    <SidebarMenuButton asChild>
                                        <a href={item.url}>
                                            <item.icon />
                                            <span>{item.title}</span>
                                        </a>
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                            ))}
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarContent>
            <SidebarFooter>
                <SidebarGroup>
                    <SidebarGroupContent>
                        <SidebarMenu>
                            {footer.map((item) => (
                                <SidebarMenuItem key={item.title} className={currentPath == item.url ? "[&>*]:bg-primary! [&>*]:text-primary-foreground!" : ""}>
                                    <SidebarMenuButton asChild>
                                        <a href={item.url}>
                                            <item.icon />
                                            <span>{item.title}</span>
                                        </a>
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                            ))}
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarFooter>
        </Sidebar>
    )
}
