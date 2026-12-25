import * as React from "react"
import { Slot } from "@radix-ui/react-slot"

import { cn } from "@/lib/utils"

// メニューはページ移動の唯一の手段なので、窓の幅で隠したり閉じたりしない。
// data-slot の名前は、index.css の配色ごとの見た目が参照する。

function SidebarProvider({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-wrapper"
      className={cn("flex min-h-svh w-full", className)}
      {...props}
    />
  )
}

/** 左に固定して浮かせた面。幅は `--sidebar-width`。 */
function Sidebar({ className, children, ...props }: React.ComponentProps<"div">) {
  return (
    <div data-slot="sidebar" className="text-sidebar-foreground">
      {/* 固定した面の分だけ、本文を右に寄せる */}
      <div data-slot="sidebar-gap" className="relative w-(--sidebar-width) bg-transparent" />
      <div
        data-slot="sidebar-container"
        className={cn(
          "fixed inset-y-0 left-0 z-10 flex h-svh w-(--sidebar-width) p-2",
          className
        )}
        {...props}
      >
        <div
          data-slot="sidebar-inner"
          className="bg-sidebar border-sidebar-border flex h-full w-full flex-col rounded-lg border shadow-sm"
        >
          {children}
        </div>
      </div>
    </div>
  )
}

function SidebarContent({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-content"
      className={cn("flex min-h-0 flex-1 flex-col gap-2 overflow-auto", className)}
      {...props}
    />
  )
}

function SidebarFooter({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="sidebar-footer"
      className={cn("flex flex-col gap-2 p-2", className)}
      {...props}
    />
  )
}

function SidebarMenu({ className, ...props }: React.ComponentProps<"ul">) {
  return (
    <ul
      data-slot="sidebar-menu"
      className={cn("flex w-full min-w-0 flex-col gap-1", className)}
      {...props}
    />
  )
}

function SidebarMenuItem({ className, ...props }: React.ComponentProps<"li">) {
  return (
    <li
      data-slot="sidebar-menu-item"
      className={cn("relative", className)}
      {...props}
    />
  )
}

/** 項目の見た目を、子の要素（リンク）に当てる。 */
function SidebarMenuButton({ className, ...props }: React.ComponentProps<typeof Slot>) {
  return (
    <Slot
      data-slot="sidebar-menu-button"
      className={cn(
        "flex h-8 w-full items-center gap-2 overflow-hidden rounded-md p-2 text-left text-sm outline-hidden ring-sidebar-ring transition-[width,height,padding] hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 active:bg-sidebar-accent active:text-sidebar-accent-foreground [&>span:last-child]:truncate [&>svg]:size-4 [&>svg]:shrink-0",
        className
      )}
      {...props}
    />
  )
}

export {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
}
