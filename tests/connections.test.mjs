import test from "node:test";
import assert from "node:assert/strict";
import { lib, read } from "./load.mjs";

const C = await lib("connections");
const conn = (over) => ({ kind: "open", proto: "tcp", pid: 5, name: "chrome.exe", local: "192.168.1.9", localPort: 50000, remote: "142.250.1.1", remotePort: 443, sites: [], state: "established", thisPc: false, ...over });

test("connections of one app to one place are one row", () => {
  const rows = C.group([conn({ localPort: 1 }), conn({ localPort: 2, pid: 6 }), conn({ localPort: 3 }), conn({ remotePort: 80 }), conn({ name: "Code.exe", pid: 9 })]);
  assert.deepEqual(rows.map((r) => [r.name, r.port, r.count, r.pids]), [["chrome.exe", 443, 3, [5, 6]], ["chrome.exe", 80, 1, [5]], ["Code.exe", 443, 1, [9]]]);
  assert.equal(new Set(rows.map((r) => r.id)).size, rows.length, "ids are the list's keys");
  // two nameless ones (their processes have ended) are not the same app
  assert.equal(C.group([conn({ name: "", pid: 1 }), conn({ name: "", pid: 2 })]).length, 2);
});

test("a listening port shows the address it listens on, and who can reach it", () => {
  const [any, own] = C.group([
    conn({ kind: "listening", local: "0.0.0.0", localPort: 3389, remote: "", remotePort: 0, state: "" }),
    conn({ kind: "listening", local: "127.0.0.1", localPort: 5432, remote: "", remotePort: 0, state: "", thisPc: true }),
  ]);
  assert.deepEqual([any.address, any.port, C.service(any.port), C.reachable(any)], ["0.0.0.0", 3389, "RDP", true]);
  assert.deepEqual([own.port, C.service(own.port), C.reachable(own)], [5432, "PostgreSQL", false]);
  assert.equal(C.reachable(C.group([conn({})])[0]), false);
});

test("search by app, address, port and service", () => {
  const [r] = C.group([conn({})]);
  for (const q of ["", "chr", "142.250", "443", ":443", "44", "https", "chrome 443"]) assert.ok(C.matches(r, q), q);
  for (const q of ["firefox", ":80", "chrome 80", ":chrome"]) assert.ok(!C.matches(r, q), q);
});

test("short-lived UDP ports of an app are one quiet row at the end, known services are not", () => {
  const udp = (localPort, over = {}) => conn({ kind: "listening", proto: "udp", local: "0.0.0.0", localPort, remote: "", remotePort: 0, state: "", ...over });
  const rows = C.group([udp(50001), udp(50002, { local: "127.0.0.1", thisPc: true }), udp(5353), udp(51820, { name: "wg.exe" }), conn({ kind: "listening", localPort: 60000, remote: "", state: "" })]);
  assert.deepEqual(rows.map((r) => [r.name, r.port, r.count]), [["chrome.exe", 5353, 1], ["wg.exe", 51820, 1], ["chrome.exe", 60000, 1], ["chrome.exe", 0, 2]], "a TCP port up there is a real one");
  const temp = rows.at(-1);
  assert.deepEqual([temp.ports, temp.address, temp.thisPc, C.reachable(temp)], [[50001, 50002], "", false, false]);
  assert.ok(C.matches(temp, "50002") && !C.matches(temp, "50003"));
});

test("a site's name is found too", () => {
  const [r] = C.group([conn({ sites: ["www.example.com", "e1.cdn.net"] })]);
  assert.ok(C.matches(r, "example") && C.matches(r, "cdn 443") && C.matches(r, "142."));
  assert.deepEqual(C.group([conn({ kind: "listening", sites: undefined })])[0].sites, []);
});

test("one port on several addresses of this PC is one service", () => {
  const on = (local, thisPc = false) => conn({ kind: "listening", proto: "udp", local, localPort: 5353, remote: "", remotePort: 0, state: "", thisPc });
  const rows = C.group([on("192.168.1.9"), on("172.20.80.1"), on("127.0.0.1", true)]);
  assert.equal(rows.length, 2, "what stays inside this PC is told apart");
  assert.equal(C.endpoint(rows[0]), "192.168.1.9:5353\n172.20.80.1:5353");
  assert.ok(C.matches(rows[0], "172.20"));
});

test("an IPv6 address is written with brackets", () => {
  assert.equal(C.endpoint(C.group([conn({ remote: "2a00:1450::1" })])[0]), "[2a00:1450::1]:443");
  assert.equal(C.endpoint(C.group([conn({})])[0]), "142.250.1.1:443");
});

test("the backend's words are the ones the page translates", () => {
  const rust = read("src-tauri/src/connections.rs");
  assert.match(rust, /rename_all = "lowercase"\)\]\s*pub enum Kind \{[\s\S]*?Open,[\s\S]*?Listening,/);
  for (const w of ["opening", "closing", "established"]) assert.ok(rust.includes(`"${w}"`), w);
});
