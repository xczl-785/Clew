/** Shared, non-executing projection of application_settings::LanguageSelection. */
export type LanguageState = {
  preference: string;
  locale: "zh-Hans" | "zh-Hant" | "en";
  source: string;
  version: string;
  writable: boolean;
};
