import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IS_MAC } from "../lib/platform";

type Notch = { present: boolean; width: number; height: number };

/**
 * macOS: puts the camera notch's size (in CSS px) into --notch-w / --notch-h
 * on <html>, so the island can match it exactly. Updates when displays change.
 */
export function useNotch() {
  useEffect(() => {
    if (!IS_MAC) return;
    const apply = (n: Notch) => {
      if (!n.present) return; // the window is hidden then; keep the last size
      const root = document.documentElement.style;
      root.setProperty("--notch-w", `${n.width}px`);
      root.setProperty("--notch-h", `${n.height}px`);
    };
    invoke<Notch>("notch_info").then(apply).catch(() => {});
    const un = listen<Notch>("notch-changed", (e) => apply(e.payload));
    return () => {
      un.then((f) => f());
    };
  }, []);
}
