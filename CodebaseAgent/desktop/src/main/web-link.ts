/** Only this normalized URL may appear in the native confirmation and reach the OS. */
export function checkedWebLink(raw: unknown): URL {
  if (
    typeof raw !== "string" ||
    raw.length < 1 ||
    raw.length > 4096 ||
    !/^(https?):\/\//i.test(raw) ||
    /[\\\s\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/u.test(raw) ||
    /%(?:0[0-9a-f]|1[0-9a-f]|7f)/i.test(raw)
  )
    throw Error("invalid_web_link");
  const u = new URL(raw);
  if (
    !["http:", "https:"].includes(u.protocol) ||
    !u.hostname ||
    u.username ||
    u.password ||
    /^https?:\/\/[^/?#]*@/i.test(raw)
  )
    throw Error("invalid_web_link");
  return u;
}
