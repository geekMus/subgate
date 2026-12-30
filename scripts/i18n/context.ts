import path from "node:path";
export const HAN = /\p{Script=Han}/u;
export const root = path.resolve(import.meta.dirname, "../..");
export const problems: string[] = [];

export function rel(p: string) { return path.relative(root, p).replace(/\\/g, "/"); }
