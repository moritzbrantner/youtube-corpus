import { expect, test } from "bun:test";

import { DEFAULT_LOCAL_SERVER_ORIGIN, devProxyTarget } from "../../src/app/local-server";

test("the dev proxy follows YOUTUBE_CORPUS_SERVER and defaults to the local server", () => {
  expect(devProxyTarget(undefined)).toBe(DEFAULT_LOCAL_SERVER_ORIGIN);
  expect(devProxyTarget("")).toBe(DEFAULT_LOCAL_SERVER_ORIGIN);
  expect(devProxyTarget("http://127.0.0.1:1421/")).toBe("http://127.0.0.1:1421");
});

test("a dev proxy target that is not an http(s) URL is rejected by name", () => {
  for (const value of ["1421", "localhost:1421", "ftp://127.0.0.1"]) {
    expect(() => devProxyTarget(value)).toThrow("YOUTUBE_CORPUS_SERVER");
  }
});
