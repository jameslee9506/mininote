import { describe, expect, it } from "vitest";
import { vaultLabel } from "./vaultLabel";

describe("vaultLabel", () => {
  const home = "/Users/me";

  it("names the folder and the folder it is in, home shortened to ~", () => {
    expect(vaultLabel("/Users/me/Documents/Work", home)).toEqual({ name: "Work", location: "~/Documents" });
    expect(vaultLabel("/Users/me/Notes", home)).toEqual({ name: "Notes", location: "~" });
    expect(vaultLabel("/Volumes/One Touch/Notes", home)).toEqual({ name: "Notes", location: "/Volumes/One Touch" });
  });

  it("shortens only the home folder itself, not a name that starts with it", () => {
    expect(vaultLabel("/Users/me2/Notes", home)).toEqual({ name: "Notes", location: "/Users/me2" });
    expect(vaultLabel("/Users/me", home)).toEqual({ name: "me", location: "/Users" });
    expect(vaultLabel("/Users/me/Notes", null)).toEqual({ name: "Notes", location: "/Users/me" });
  });

  it("keeps the separator of a root", () => {
    expect(vaultLabel("/notes", home)).toEqual({ name: "notes", location: "/" });
    expect(vaultLabel("/", home)).toEqual({ name: "/", location: "" });
    expect(vaultLabel("C:\\Notes", null)).toEqual({ name: "Notes", location: "C:\\" });
    expect(vaultLabel("C:\\", null)).toEqual({ name: "C:\\", location: "" });
    expect(vaultLabel("\\\\server\\share\\Notes", null)).toEqual({ name: "Notes", location: "\\\\server\\share" });
  });

  it("composes Hangul for display", () => {
    expect(vaultLabel("/Users/me/\u1100\u1161/\u1102\u1161", home)).toEqual({ name: "\ub098", location: "~/\uac00" });
  });
});
