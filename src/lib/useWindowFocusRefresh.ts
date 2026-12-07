import { useEffect, useRef } from "react";

/**
 * Triggers a silent refresh whenever the application window regains focus or
 * becomes visible again (for example, right after dropping files manually in Explorer).
 */
export function useWindowFocusRefresh(onRefresh: () => void, enabled = true) {
  const callbackRef = useRef(onRefresh);
  callbackRef.current = onRefresh;
  const lastRunRef = useRef(0);

  useEffect(() => {
    if (!enabled) return;

    const trigger = () => {
      const now = Date.now();
      if (now - lastRunRef.current < 300) return;
      lastRunRef.current = now;
      callbackRef.current();
    };

    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        trigger();
      }
    };

    window.addEventListener("focus", trigger);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("focus", trigger);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [enabled]);
}
