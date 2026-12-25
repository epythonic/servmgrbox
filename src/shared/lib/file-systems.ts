/** Когда файловая система требует внимания: одно правило для «Обзора» и «Места на диске». */
import type { FileSystem } from "../api/models";

/** Занятая больше чем на столько процентов требует внимания. То же относится к inode. */
export const fullPercent = 90;

/** Что с файловой системой не так; пустой список — всё в порядке. */
export function troublesOf({ silent, space, inodes }: FileSystem): ("silent" | "space" | "inodes")[] {
  return [
    ...(silent ? ["silent" as const] : []),
    ...(space && space.percent > fullPercent ? ["space" as const] : []),
    ...(inodes && inodes.percent > fullPercent ? ["inodes" as const] : []),
  ];
}
