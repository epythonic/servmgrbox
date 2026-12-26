/** Проверки чистых правил экранов контейнеров: порядок, поиск, отбор, действия и форма создания. */
import { describe, expect, it } from "vitest";
import type { Container, ContainerDraft, ContainerImage, ContainerState } from "@/shared/api/models";
import { actionsFor, countContainers, imageName, loadOf, visibleContainers, visibleImages } from "./containers";
import { inTrouble } from "@/shared/lib/container-state";
import { draftOf, emptyForm, isTouched, problemOf, type CreationForm } from "./creation";

/** Контейнер, изменённый по `change`. */
function container(name: string, change: Partial<Container> = {}): Container {
  return { id: `${name}0000000000000000`, name, image: `${name}:1`, state: "running", stateRaw: null, health: null, startedAt: null, finishedAt: null, runningSeconds: null, exitCode: null, outOfMemory: false, ports: [], restartPolicy: null, autoRemove: false, project: null, ...change };
}

/** Имена по порядку показа. */
const names = (items: readonly { name: string }[]): string => items.map((item) => item.name).join(" ");

describe("containers", () => {
  const all = [
    container("web"),
    container("old", { state: "exited", exitCode: 0 }),
    container("loop", { state: "restarting", exitCode: 3 }),
    container("api", { health: "unhealthy", project: "shop" }),
    container("job", { state: "exited", exitCode: 7 }),
    container("killed", { state: "exited", exitCode: 137 }),
    container("db", { state: "paused" }),
  ];

  it("show the ones in trouble first, then the running, then the rest", () => {
    expect(names(visibleContainers(all, "", "all"))).toBe("api job loop db web killed old");
  });

  it("do not call a container stopped from outside a failure", () => {
    for (const code of [130, 137, 143]) expect(inTrouble(container("a", { state: "exited", exitCode: code })), String(code)).toBe(false);
    expect(inTrouble(container("a", { state: "exited", exitCode: 1 }))).toBe(true);
    expect(inTrouble(container("a", { state: "created" }))).toBe(false);
    // Тот же код 137, но контейнер не останавливали: ему не хватило памяти.
    expect(inTrouble(container("a", { state: "exited", exitCode: 137, outOfMemory: true }))).toBe(true);
  });

  it("are searched by name, image, project and id, whatever the filter", () => {
    expect(names(visibleContainers(all, " SHOP ", "all"))).toBe("api");
    expect(names(visibleContainers(all, "web:1", "all"))).toBe("web");
    expect(names(visibleContainers(all, "db0000", "running"))).toBe("db");
    expect(names(visibleContainers(all, "db", "stopped"))).toBe("");
    expect(countContainers(all)).toEqual({ all: 7, trouble: 3, running: 4, stopped: 3 });
  });

  it("are found by a published port, also inside a range, and not by a part of another number", () => {
    const published = [
      container("web", { ports: ["0.0.0.0:80->80/tcp", "[::]:80->80/tcp"] }), container("near", { ports: ["0.0.0.0:8080->80/tcp"] }),
      container("range", { ports: ["0.0.0.0:8000-8002->9000-9002/tcp", "[::]:8000-8002->9000-9002/tcp"] }), container("closed", { ports: ["80/tcp"] }),
    ];
    const found = (query: string): string => names(visibleContainers(published, query, "all"));
    expect([found(":80"), found(":8001"), found(":9001"), found(":8003")]).toEqual(["web", "range", "", ""]);
    expect(found("8080")).toBe("near");
  });

  it("offer only the actions that can succeed", () => {
    const offered: [ContainerState, string][] = [
      ["running", "stop restart pause"], ["restarting", "stop restart"], ["paused", "unpause"], ["exited", "start remove"],
      ["created", "start remove"], ["dead", "remove"], ["removing", ""], ["other", ""],
    ];
    for (const [state, actions] of offered) expect(actionsFor(container("web", { state })).join(" "), state).toBe(actions);
  });

  it("find their load by the beginning of the id", () => {
    const load = [{ id: "", cpuPercent: 9, memoryPercent: null, memoryUsageBytes: null, memoryLimitBytes: null }, { id: "web00", cpuPercent: 1, memoryPercent: null, memoryUsageBytes: null, memoryLimitBytes: null }];
    expect(loadOf(container("web"), load)?.cpuPercent).toBe(1);
    expect(loadOf(container("db"), load)).toBeNull();
  });
});

describe("images", () => {
  /** Образ с этим именем и меткой. */
  const image = (id: string, repository: string | null, tag: string | null): ContainerImage => ({ id, repository, tag, sizeBytes: null, createdAt: null });

  it("are named by their tag, and by the id only without a name", () => {
    expect(imageName(image("aa", "nginx", "1"))).toBe("nginx:1");
    expect(imageName(image("aa", null, null))).toBe("aa");
    expect(visibleImages([image("00", null, null), image("bb", "web", "2"), image("bb", "web", "1")], "").map(imageName)).toEqual(["web:1", "web:2", "00"]);
  });
});

describe("the form of a new container", () => {
  /** Черновик из формы с этими полями. */
  const draft = (change: Partial<CreationForm>): ContainerDraft => draftOf({ ...emptyForm(), image: "nginx:1", ...change });

  it("sends one value per line and keeps the spaces of a variable", () => {
    expect(draft({ ports: " 80:80 \n\n8080 ", environment: "A= b \n" })).toMatchObject({ image: "nginx:1", ports: ["80:80", "8080"], environment: ["A= b "], volumes: [] });
  });

  it("accepts what the server accepts", () => {
    const good: Partial<CreationForm>[] = [
      {}, { image: "ghcr.io:443/a/b@sha256:00ff" }, { name: "web_1.old-2" }, { command: "sh -c 'echo \"a\"; id'" }, { command: "a\\ b \"c\\\"d\"" },
      { ports: "80\n8080:80\n127.0.0.1:8080:80/udp\n[::1]:8080:80\n127.0.0.1::80\n8000-8010:8000-8010" },
      { environment: "A=\nB=c=d" }, { volumes: "data:/data\n/srv:/srv:ro" }, { memory: "512m", cpus: "1.5" }, { cpus: ".5" }, { restartPolicy: "always" }, { removeOnExit: true },
    ];
    for (const form of good) expect(problemOf(draft(form)), JSON.stringify(form)).toBeNull();
  });

  it("names the field and the value that are wrong", () => {
    const wrong: [Partial<CreationForm>, string, string][] = [
      [{ image: "" }, "image", ""], [{ image: "--privileged" }, "image", "--privileged"], [{ image: "a b" }, "image", "a b"], [{ name: "-x" }, "name", "-x"],
      [{ command: "echo 'a" }, "command", "echo 'a"], [{ command: "a\\" }, "command", "a\\"], [{ ports: "80\nweb:80" }, "ports", "web:80"],
      [{ environment: "KEY" }, "environment", "KEY"], [{ volumes: "data:rel" }, "volumes", "data:rel"], [{ network: "a b" }, "network", "a b"],
      [{ memory: "1.5g" }, "memory", "1.5g"], [{ memory: "0" }, "memory", "0"], [{ cpus: "0" }, "cpus", "0"], [{ removeOnExit: true, restartPolicy: "always" }, "restart", "always"],
    ];
    for (const [form, field, value] of wrong) expect(problemOf(draft(form)), JSON.stringify(form)).toEqual({ field, value });
  });

  it("knows whether anything would be lost", () => {
    expect(isTouched(emptyForm())).toBe(false);
    expect(isTouched({ ...emptyForm(), ports: " \n" })).toBe(false);
    expect(isTouched({ ...emptyForm(), ports: "80" })).toBe(true);
    expect(isTouched({ ...emptyForm(), removeOnExit: true })).toBe(true);
  });
});
