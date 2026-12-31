import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import "./index.css";
import { SidebarProvider } from "@/components/ui/sidebar"
import { ThemeProvider } from "@/components/theme-provider"
import { BrowserRouter, Routes, Route } from "react-router";
import { AppSidebar } from "@/components/app-sidebar"
import { OpenPage, ScrollToTop } from "@/components/open-page"

import { InputSettings } from "@/pages/input"
import { Appearance } from "@/pages/appearance"
import { Keys } from "@/pages/keys"
import { Conversion } from "@/pages/conversion"
import { Learning } from "@/pages/learning"
import { Rewrite } from "@/pages/rewrite"
import { UserDictionary } from "@/pages/dictionary"
import { About } from "@/pages/about"
import { Toaster } from "@/components/ui/sonner"
import { loadBundledFont } from "@/lib/bundled-font"
import { watchClose } from "@/lib/close"

loadBundledFont();
watchClose();

function render() {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <SidebarProvider className="[--sidebar-width:13rem] max-sm:[--sidebar-width:4rem]">
        <BrowserRouter>
          <OpenPage />
          <ScrollToTop />
          <AppSidebar />
          <main tabIndex={-1} className="min-w-0 flex-1 p-6 max-sm:p-3">
            <ThemeProvider>
              <div className="mx-auto max-w-4xl">
                <Routes>
                  <Route path="/" element={<InputSettings />} />
                  <Route path="/conversion" element={<Conversion />} />
                  <Route path="/learning" element={<Learning />} />
                  <Route path="/rewrite" element={<Rewrite />} />
                  <Route path="/dictionary" element={<UserDictionary />} />
                  <Route path="/keys" element={<Keys />} />
                  <Route path="/appearance" element={<Appearance />} />
                  <Route path="/about" element={<About />} />
                </Routes>
              </div>
              <Toaster />
            </ThemeProvider>
          </main>
        </BrowserRouter>
      </SidebarProvider>
    </React.StrictMode>,
  );
}

invoke<string | null>("initial_page")
  .catch(() => null)
  .then((page) => {
    if (page) {
      window.history.replaceState(null, "", page);
    }
    render();
  });
