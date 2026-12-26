/** Проблемы и непроведённые проверки словами на языке интерфейса. */
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { rebootText } from "@/shared/lib/reboot-need";
import type { Problem, Unchecked } from "./rules";

/** Слова для компонентов центра проблем; следуют за сменой языка. */
export function useProblemWords() {
  const { t } = useI18n();
  const format = useFormatters();

  /** Что случилось, одной фразой. */
  function problemText({ fact }: Problem): string {
    switch (fact.kind) {
      case "disk": return t(`problems.fact.${fact.by}`, { mount: fact.mount, percent: format.percent(fact.percent) });
      case "memory": return t("problems.fact.memory", { available: format.bytes(fact.availableBytes), percent: format.percent(fact.availablePercent) });
      case "load": return t("problems.fact.load", { load: format.fixed(fact.load, 2), cores: fact.cores }, fact.cores);
      case "service": return t("problems.fact.service", { name: fact.name });
      case "container": return t(`problems.fact.${fact.trouble}`, { name: fact.name });
      case "fixes": return t("security.verdict.waiting", { count: format.number(fact.count) }, fact.count);
      case "reboot": {
        const { key, params } = rebootText(fact.need);
        return t(`rebootNeed.${key}`, params);
      }
    }
  }

  /** Что не проверено и почему; слова сервера идут следом. */
  function uncheckedText(item: Unchecked): string {
    /** Причина и слова сервера одной строкой. */
    const joined = (text: string, detail: string): string => (detail ? `${text}. ${t("operations.serverMessage")}: ${detail}` : text);
    switch (item.check) {
      case "silentDisk": return t("problems.unchecked.silentDisk", { mount: item.mount });
      case "services": return joined(t("problems.unchecked.services"), item.detail);
      case "containers": return joined(t(`problems.unchecked.containers.${item.reason}`), item.detail);
      case "fixes": return item.reason === "oldLists" || item.reason === "silentSource" ? t(`problems.unchecked.${item.reason}`) : t(`security.verdict.${item.reason}`, { manager: item.manager });
      case "reboot": {
        const { key, params } = rebootText(item.need);
        return t(`rebootNeed.${key}`, params);
      }
      default: return t(`problems.unchecked.${item.check}`);
    }
  }

  return { problemText, uncheckedText };
}
