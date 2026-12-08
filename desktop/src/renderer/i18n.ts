import { useSyncExternalStore } from "react";
import type { LanguageState } from "../desktop-language";

let current: LanguageState = {
  preference: "auto",
  locale: "zh-Hans",
  source: "pending",
  version: "",
  writable: false,
};
const listeners = new Set<() => void>();
export function languageState() {
  return current;
}
export function applyLanguage(state: LanguageState) {
  current = state;
  document.documentElement.lang = state.locale;
  for (const notify of listeners) notify();
}
export function subscribeLanguage(notify: () => void) {
  listeners.add(notify);
  return () => {
    listeners.delete(notify);
  };
}
export function useLanguage() {
  return useSyncExternalStore(subscribeLanguage, languageState, languageState);
}
export function textFor(
  locale: LanguageState["locale"],
  zh: string,
  en: string,
  hant: string,
) {
  return locale === "en" ? en : locale === "zh-Hant" ? hant : zh;
}
export function translate(zh: string, en: string, hant: string) {
  return textFor(current.locale, zh, en, hant);
}
export function useI18n() {
  useLanguage();
  return translate;
}

import { catalog } from "./locale-catalog";
/** Call only for authored UI copy, never arbitrary rendered user content. */
export function tr(key: string): string {
  if (!Object.hasOwn(catalog, key)) return key;
  const v = catalog[key]!;
  return translate(key, v[0], v[1]);
}
