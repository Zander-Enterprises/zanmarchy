// When a chat was last used, in a few words.

const time = new Intl.DateTimeFormat("en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
const thisYear = new Intl.DateTimeFormat("en", { day: "numeric", month: "short" });
const otherYear = new Intl.DateTimeFormat("en", { day: "numeric", month: "short", year: "numeric" });

export function whenOf(usedMs: number, now = new Date()): string {
  const used = new Date(usedMs);
  if (used.toDateString() === now.toDateString()) return `Today ${time.format(used)}`;
  // By the calendar, as a day is not always 24 hours.
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (used.toDateString() === yesterday.toDateString()) return "Yesterday";
  return (used.getFullYear() === now.getFullYear() ? thisYear : otherYear).format(used);
}
