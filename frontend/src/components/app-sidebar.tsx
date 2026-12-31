import { NavLink } from "react-router"

import {
    Sidebar,
    SidebarContent,
    SidebarFooter,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
} from "@/components/ui/sidebar"
import { PRODUCT_MENU, SETTINGS_MENU, type MenuItem } from "@/lib/menu"

function Menu({ items }: { items: MenuItem[] }) {
    return (
        <SidebarMenu className="gap-0.5">
            {items.map((item) => (
                <SidebarMenuItem key={item.url}>
                    <SidebarMenuButton
                        className="h-10 gap-3 rounded-lg px-3 max-sm:justify-center max-sm:gap-0 max-sm:px-2 font-medium hover:bg-foreground/6 aria-[current=page]:bg-foreground/12! forced-colors:aria-[current=page]:bg-[Highlight]! aria-[current=page]:font-bold [&>svg]:size-5 [&>svg]:text-muted-foreground aria-[current=page]:[&>svg]:text-foreground"
                    >
                        <NavLink to={item.url} end title={item.title}>
                            <item.icon aria-hidden />
                            <span className="max-sm:sr-only">{item.title}</span>
                        </NavLink>
                    </SidebarMenuButton>
                </SidebarMenuItem>
            ))}
        </SidebarMenu>
    )
}

export function AppSidebar() {
    return (
        <Sidebar className="p-3 pr-0 max-sm:p-2 max-sm:pr-0 *:data-[slot=sidebar-inner]:rounded-2xl!">
            <SidebarContent className="p-2 max-sm:p-1">
                <Menu items={SETTINGS_MENU} />
            </SidebarContent>
            <SidebarFooter className="border-t max-sm:p-1">
                <Menu items={PRODUCT_MENU} />
            </SidebarFooter>
        </Sidebar>
    )
}
