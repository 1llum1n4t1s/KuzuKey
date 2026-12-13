import { NavLink } from "react-router"

import {
    Sidebar,
    SidebarContent,
    SidebarGroup,
    SidebarGroupContent,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
} from "@/components/ui/sidebar"
import { MENU } from "@/lib/menu"

export function AppSidebar() {
    return (
        // 角丸の枠で浮かせた一覧。表示中の項目は、灰色の地で示す
        <Sidebar variant="floating" className="p-3 pr-0 *:data-[slot=sidebar-inner]:rounded-2xl!">
            <SidebarContent>
                <SidebarGroup className="p-2">
                    <SidebarGroupContent>
                        <SidebarMenu className="gap-0.5">
                            {MENU.map((item) => (
                                <SidebarMenuItem key={item.url}>
                                    {/* NavLink は、表示中のページに aria-current="page" を付ける。画面は読み直さない */}
                                    <SidebarMenuButton
                                        asChild
                                        className="h-10 gap-3 rounded-lg px-3 font-bold hover:bg-foreground/6 aria-[current=page]:bg-foreground/12!"
                                    >
                                        <NavLink to={item.url} end>
                                            <img src={item.icon} alt="" className="size-5 shrink-0" />
                                            <span>{item.title}</span>
                                        </NavLink>
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                            ))}
                        </SidebarMenu>
                    </SidebarGroupContent>
                </SidebarGroup>
            </SidebarContent>
        </Sidebar>
    )
}
