import React from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { SidebarProvider } from "@/components/ui/sidebar"
import { ThemeProvider } from "@/components/theme-provider"
import { BrowserRouter, Routes, Route } from "react-router";
import { AppSidebar } from "@/components/app-sidebar"

import { General } from "@/pages/general"
import { Appearance } from "@/pages/appearance"
import { Keys } from "@/pages/keys"
import { Conversion } from "@/pages/conversion"
import { UserDictionary } from "@/pages/dictionary"
import { Zenzai } from "@/pages/zenzai"
import { About } from "@/pages/about"
import { Toaster } from "@/components/ui/sonner"
import { loadBundledFont } from "@/lib/bundled-font"
import { watchClose } from "@/lib/close"

loadBundledFont();
watchClose();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <SidebarProvider style={{ "--sidebar-width": "13rem" } as React.CSSProperties}>
      <BrowserRouter>
        <AppSidebar />
        <main className="min-w-0 flex-1 p-6">
          <ThemeProvider>
            <Routes>
              <Route path="/" element={<General />} />
              <Route path="/conversion" element={<Conversion />} />
              <Route path="/dictionary" element={<UserDictionary />} />
              <Route path="/keys" element={<Keys />} />
              <Route path="/appearance" element={<Appearance />} />
              <Route path="/zenzai" element={<Zenzai />} />
              <Route path="/about" element={<About />} />
            </Routes>
            <Toaster />
          </ThemeProvider>
        </main>
      </BrowserRouter>
    </SidebarProvider>
  </React.StrictMode>,
);
