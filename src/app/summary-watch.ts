/**
 * Когда запоминать сводки серверов: как только изменилась нынешняя, то есть
 * после проверки и после скрытия проблемы. Адрес сервера берётся здесь же:
 * центр проблем о списке серверов не знает.
 */
import { onScopeDispose, watch } from "vue";
import { useSummaries } from "@/features/problems/summaries";
import { useServers } from "@/features/servers/store";

/** Как часто проверять, не устарело ли показанное. */
const clockPeriodMs = 30_000;

/** Запоминает сводки подключённых серверов, пока жив компонент. */
export function useSummaryWatch(): void {
  const summaries = useSummaries();
  const servers = useServers();
  watch(
    () => new Map(servers.list.flatMap(({ id }) => {
      const live = summaries.liveOf(id);
      return live ? [[id, JSON.stringify(live)] as const] : [];
    })),
    (after, before) => {
      for (const [id, summary] of after) {
        const server = servers.find(id);
        if (server && before.get(id) !== summary) summaries.remember(server);
      }
    },
  );

  const clock = window.setInterval(summaries.tick, clockPeriodMs);
  // Пока окна не было видно, чтений не было: показанное могло устареть.
  document.addEventListener("visibilitychange", summaries.tick);
  onScopeDispose(() => {
    window.clearInterval(clock);
    document.removeEventListener("visibilitychange", summaries.tick);
  });
}
