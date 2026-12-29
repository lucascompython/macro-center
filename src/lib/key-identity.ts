export type KeyKind = "physical" | "logical" | "character";

export function keyKind(key: string): KeyKind {
  if (!key || key.startsWith("physical:")) return "physical";
  return [...key].length === 1 ? "character" : "logical";
}

export function keyLabel(key: string) {
  if (key === "physical:AltRight") return "AltRight / AltGr";
  if (key === " ") return "Space";
  return key.replace(/^physical:/, "");
}

export function captureKey(kind: KeyKind, { key, code }: Pick<KeyboardEvent, "key" | "code">) {
  if (kind === "physical") {
    if (!code || code === "Unidentified") return;
    return code === "Pause" ? "Pause" : `physical:${code}`;
  }
  if (kind === "character") return [...key].length === 1 ? key : undefined;
  if (key === " ") return "Space";
  if (key === "AltGraph") return "AltGr";
  if ([...key].length > 1 && !["Dead", "Process", "Unidentified"].includes(key)) return key;
}
