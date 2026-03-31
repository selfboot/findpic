import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const outputDir = path.join(root, "bundle", "bin");

fs.rmSync(outputDir, { recursive: true, force: true });
fs.mkdirSync(outputDir, { recursive: true });

const candidates = [
  ["target/release/findpic-cli", "findpic-cli"],
  ["target/release/findpic-cli.exe", "findpic-cli.exe"],
  ["target/debug/findpic-cli", "findpic-cli"],
  ["target/debug/findpic-cli.exe", "findpic-cli.exe"],
  ["target/x86_64-pc-windows-gnu/release/findpic-cli.exe", "findpic-cli.exe"]
];

let copied = 0;
const copiedNames = new Set();

for (const [relativeSource, outputName] of candidates) {
  const source = path.join(root, relativeSource);
  const destination = path.join(outputDir, outputName);

  if (!fs.existsSync(source) || copiedNames.has(outputName)) {
    continue;
  }

  fs.copyFileSync(source, destination);
  copied += 1;
  copiedNames.add(outputName);
  console.log(`Copied backend: ${relativeSource} -> bundle/bin/${outputName}`);
}

if (copied === 0) {
  throw new Error("No backend binaries were found to copy.");
}
