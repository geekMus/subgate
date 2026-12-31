import { describe, expect, test } from "bun:test";
import { YAML } from "bun";

const defaults = { PORT: "27100", ADMIN_PORT: "27101", EXCHANGE_PORT: "27104" };

function read(name: string) {
  return Bun.file(new URL(`../${name}`, import.meta.url)).text();
}

describe("Subgate runtime listener contract", () => {
  for (const file of ["Dockerfile", "Dockerfile.cross"]) {
    test(`${file} declares all three TCP ports in the final image`, async () => {
      const runner = (await read(file)).split(/^FROM\s+/im).at(-1)!;
      for (const [key, port] of Object.entries(defaults)) {
        expect(runner).toMatch(new RegExp(`^ENV ${key}=${port}$`, "m"));
      }
      const ports = Array.from(runner.matchAll(/^EXPOSE[ \t]+(.+)$/gim))
        .flatMap(([, line]) => line!.trim().split(/\s+/))
        .map((port) => port.replace(/\/tcp$/, ""));
      expect(ports.sort()).toEqual(Object.values(defaults).sort());
    });
  }

  test("Compose publishes the public listener and loopback admin only", async () => {
    const { subgate } = YAML.parse(await read("docker-compose.yml")).services;
    const resolveDefaults = (value: string) => value.replace(/\$\{\w+:-([^}]+)\}/g, "$1");
    for (const [key, port] of Object.entries(defaults)) {
      expect(resolveDefaults(String(subgate.environment[key]))).toBe(port);
    }
    expect(subgate.environment.NODE_MASK_ENABLED).toBe("${NODE_MASK_ENABLED:-true}");
    expect(subgate.ports.map(resolveDefaults).sort()).toEqual([
      "0.0.0.0:27100:27100",
      "127.0.0.1:27101:27101",
    ]);
    expect(subgate.network_mode).not.toBe("host");
  });
});
