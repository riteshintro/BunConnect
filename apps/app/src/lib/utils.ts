import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

/** DialogContent classes: full screen on a phone, a centered dialog on bigger screens. */
export const phoneFull =
  "max-sm:top-0 max-sm:left-0 max-sm:h-svh max-sm:max-h-none max-sm:max-w-none max-sm:translate-x-0 max-sm:translate-y-0 max-sm:rounded-none max-sm:border-0 max-sm:pt-[max(1.5rem,calc(env(safe-area-inset-top)+0.75rem))] max-sm:pb-[max(1rem,env(safe-area-inset-bottom))] max-sm:px-[max(1.5rem,env(safe-area-inset-left),env(safe-area-inset-right))] max-sm:[&>[data-slot=dialog-close]]:top-[max(1rem,calc(env(safe-area-inset-top)+0.75rem))]";
