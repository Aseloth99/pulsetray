/** The Apps page's "Connections" tab (connections.rs): grouping, search and the well-known port names. */
export interface Connection {
  kind: "open" | "listening";
  proto: "tcp" | "udp";
  pid: number;
  /** "" when the process has ended since. */
  name: string;
  local: string;
  localPort: number;
  remote: string;
  remotePort: number;
  /** Names of the other side from Windows' DNS cache, the likeliest first (dnsnames.rs); mostly one or none. */
  sites: string[];
  /** "established", "opening", "closing"; "" for a listening port. */
  state: string;
  /** Stays inside this PC; for a listening port: nobody else on the network can reach it. */
  thisPc: boolean;
}

export interface ConnRow {
  id: string;
  kind: Connection["kind"];
  proto: Connection["proto"];
  name: string;
  pids: number[];
  /** The other side (open), or the address it listens on. */
  address: string;
  /** Every address a listening port is bound to (one per network card with some programs). */
  addresses: string[];
  /** 0 = the app's short-lived UDP ports together (`ports` has them all). */
  port: number;
  ports: number[];
  sites: string[];
  state: string;
  thisPc: boolean;
  /** Connections of the same app to the same place, or how many short-lived ports. */
  count: number;
}

const SERVICES: Record<number, string> = {
  21: "FTP",
  22: "SSH",
  25: "SMTP",
  53: "DNS",
  80: "HTTP",
  123: "NTP",
  135: "RPC",
  139: "NetBIOS",
  143: "IMAP",
  443: "HTTPS",
  445: "SMB",
  465: "SMTPS",
  587: "SMTP",
  853: "DNS",
  993: "IMAPS",
  995: "POP3S",
  1433: "SQL Server",
  1900: "SSDP",
  3306: "MySQL",
  3389: "RDP",
  5353: "mDNS",
  5432: "PostgreSQL",
  5900: "VNC",
  6379: "Redis",
  8080: "HTTP",
  27017: "MongoDB",
  51820: "WireGuard",
};
/** What a port is usually for ("" when it says nothing). */
export const service = (port: number): string => SERVICES[port] ?? "";

/** Windows hands out UDP ports from here on to apps that only wait for the answers to what they asked (a browser holds
 *  dozens): not a service of this PC. Known services in that range (WireGuard) are. */
const SHORT_LIVED = 49152;
const shortLived = (c: Connection): boolean => c.kind === "listening" && c.proto === "udp" && c.localPort >= SHORT_LIVED && !service(c.localPort);

/** One row per app and place: a browser with nine connections to one server is one row with "×9". */
export function group(list: Connection[]): ConnRow[] {
  const out = new Map<string, ConnRow>();
  for (const c of list) {
    const open = c.kind === "open";
    const address = open ? c.remote : shortLived(c) ? "" : c.local;
    const temp = shortLived(c);
    const port = open ? c.remotePort : temp ? 0 : c.localPort;
    // one port on several of this PC's addresses is one service (unless only some can be reached from outside)
    const place = open || temp ? address : c.thisPc ? "this pc" : "network";
    const id = [c.kind, c.proto, c.name || c.pid, place, port, c.state].join("|");
    const row = out.get(id);
    if (row) {
      row.count++;
      row.thisPc &&= c.thisPc;
      if (temp) row.ports.push(c.localPort);
      if (!row.addresses.includes(address)) row.addresses.push(address);
      if (!row.pids.includes(c.pid)) row.pids.push(c.pid);
    } else out.set(id, { id, kind: c.kind, proto: c.proto, name: c.name, pids: [c.pid], address, addresses: [address], port, ports: [temp ? c.localPort : port], sites: open ? c.sites : [], state: c.state, thisPc: c.thisPc, count: 1 });
  }
  // the services first: they are what one looks for
  return [...out.values()].sort((a, b) => Number(a.port === 0) - Number(b.port === 0));
}

/** Every word must be found: in the app's name, the address, the port (from its start) or the service. */
export function matches(r: ConnRow, query: string, name = r.name): boolean {
  const hay = `${name} ${r.addresses.join(" ")} ${r.sites.join(" ")} ${service(r.port)} ${r.proto}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => (/^:?\d+$/.test(w) && r.ports.some((p) => String(p).startsWith(w.replace(":", "")))) || (!w.startsWith(":") && hay.includes(w)));
}

/** Can others on the network reach this listening port? The firewall may still stop them. */
export const reachable = (r: ConnRow): boolean => r.kind === "listening" && !r.thisPc && r.port !== 0;

/** "[::1]:80" / "1.2.3.4:80". */
export const endpoint = (r: ConnRow): string => r.addresses.map((a) => (a.includes(":") ? `[${a}]:${r.port}` : `${a}:${r.port}`)).join("\n");
