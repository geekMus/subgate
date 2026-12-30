import { problems } from "./i18n/context";
import { keyUses, scannedFiles } from "./i18n/scan";
import { checkCatalogs } from "./i18n/catalogs";
import { backendMap, rustLiteralCount, rustMissing } from "./i18n/backend";

const { keys, missing, namespaces } = checkCatalogs(keyUses);
const counts = {
  "翻译调用": keyUses.length,
  "唯一文案键": keys,
  "业务命名空间": namespaces,
  "缺失翻译": missing,
  "后端中文模板": rustLiteralCount,
  "后端词库条目": backendMap.size,
  "后端缺失翻译": rustMissing,
  "校验问题": problems.length,
};
console.log(JSON.stringify(counts, null, 2));
console.log("扫描源码文件:", scannedFiles);
if (problems.length) {
  const max = 120;
  for (const p of problems.slice(0, max)) console.log("ERROR " + p);
  if (problems.length > max) console.log("... and " + (problems.length - max) + " more");
  process.exit(1);
}
console.log("i18n check passed: 0 missing frontend/backend keys, 0 hardcoded Chinese, 0 placeholder mismatches.");
