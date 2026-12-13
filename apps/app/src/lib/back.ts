import { useEffect, useRef } from "react";
import { scanState } from "@/lib/scan";

/** Open full-screen views, newest last: Android Back closes only the top one. */
const stack: (() => void)[] = [];
let listener: Promise<{ unregister(): Promise<void> } | void> | null = null;

function sync() {
  if (stack.length && !listener) {
    listener = import("@tauri-apps/api/app")
      .then(({ onBackButtonPress }) => onBackButtonPress(() => !scanState.on && stack.at(-1)?.()))
      .catch(() => {});
  } else if (!stack.length && listener) {
    // Nothing open: give Back its normal meaning (leave the app) again.
    const l = listener;
    listener = null;
    void l.then((x) => x?.unregister());
  }
}

/** While mounted, Android Back calls `fn` (if this is the newest open view). */
export function useBack(fn: () => void) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    const h = () => ref.current();
    stack.push(h);
    sync();
    return () => {
      stack.splice(stack.lastIndexOf(h), 1);
      sync();
    };
  }, []);
}
