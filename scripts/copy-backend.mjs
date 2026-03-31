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

const copiedOpenCvDlls = copyWindowsOpenCvRuntime(outputDir);
if (copiedOpenCvDlls.length > 0) {
  console.log(
    `Copied OpenCV runtime DLLs: ${copiedOpenCvDlls.join(", ")}`
  );
} else if (copiedNames.has("findpic-cli.exe") && process.env.FINDPIC_REQUIRE_OPENCV_RUNTIME === "1") {
  throw new Error(
    "Windows backend was copied, but no OpenCV runtime DLLs were found. " +
      "Set FINDPIC_OPENCV_BIN_DIR or OpenCV_DIR correctly before packaging."
  );
}

function copyWindowsOpenCvRuntime(destinationDir) {
  const sourceDir = resolveOpenCvBinDir();
  if (!sourceDir) {
    return [];
  }

  const availableDlls = fs
    .readdirSync(sourceDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && /^opencv_.*\.dll$/i.test(entry.name))
    .map((entry) => entry.name);

  const preferredDlls = availableDlls.filter((name) => !/d\.dll$/i.test(name));
  const dllsToCopy = preferredDlls.length > 0 ? preferredDlls : availableDlls;

  const copiedDlls = [];
  for (const fileName of dllsToCopy) {
    const source = path.join(sourceDir, fileName);
    const destination = path.join(destinationDir, fileName);
    fs.copyFileSync(source, destination);
    copiedDlls.push(fileName);
  }

  return copiedDlls;
}

function resolveOpenCvBinDir() {
  const candidates = [];
  const pushCandidate = (candidate) => {
    if (!candidate) {
      return;
    }
    candidates.push(path.resolve(candidate));
  };

  for (const candidate of splitPaths(process.env.FINDPIC_OPENCV_BIN_DIR)) {
    pushCandidate(candidate);
  }

  for (const candidate of splitPaths(process.env.OPENCV_BIN_DIR)) {
    pushCandidate(candidate);
  }

  for (const linkPath of splitPaths(process.env.OPENCV_LINK_PATHS)) {
    pushCandidate(path.resolve(linkPath, "..", "bin"));
    pushCandidate(linkPath);
  }

  const openCvDir = process.env.OpenCV_DIR ?? process.env.OPENCV_DIR;
  if (openCvDir) {
    pushCandidate(path.join(openCvDir, "bin"));
    pushCandidate(path.join(openCvDir, "x64", "vc17", "bin"));
    pushCandidate(path.join(openCvDir, "x64", "vc16", "bin"));
    pushCandidate(path.join(openCvDir, "x64", "vc15", "bin"));
    pushCandidate(path.join(openCvDir, "x64", "vc14", "bin"));
    pushCandidate(path.join(openCvDir, "x64", "mingw", "bin"));
  }

  const chocolateyRoots = [
    "C:/tools/opencv/build",
    "C:/ProgramData/chocolatey/lib/opencv/tools/build"
  ];
  for (const base of chocolateyRoots) {
    pushCandidate(path.join(base, "bin"));
    pushCandidate(path.join(base, "x64", "vc17", "bin"));
    pushCandidate(path.join(base, "x64", "vc16", "bin"));
    pushCandidate(path.join(base, "x64", "vc15", "bin"));
    pushCandidate(path.join(base, "x64", "vc14", "bin"));
  }

  const vcpkgRoot = process.env.VCPKG_ROOT;
  if (vcpkgRoot) {
    pushCandidate(path.join(vcpkgRoot, "installed", "x64-windows", "bin"));
    pushCandidate(path.join(vcpkgRoot, "installed", "x64-windows-static", "bin"));
  }

  for (const candidate of candidates) {
    if (!fs.existsSync(candidate) || !fs.statSync(candidate).isDirectory()) {
      continue;
    }

    const hasOpenCvDll = fs.readdirSync(candidate).some((name) => {
      return /^opencv_.*\.dll$/i.test(name) && !/d\.dll$/i.test(name);
    });
    if (hasOpenCvDll) {
      return candidate;
    }
  }

  for (const candidate of candidates) {
    if (!fs.existsSync(candidate) || !fs.statSync(candidate).isDirectory()) {
      continue;
    }

    const hasAnyOpenCvDll = fs.readdirSync(candidate).some((name) => /^opencv_.*\.dll$/i.test(name));
    if (hasAnyOpenCvDll) {
      return candidate;
    }
  }

  return null;
}

function splitPaths(rawValue) {
  if (!rawValue) {
    return [];
  }

  return rawValue
    .split(/[;,]/)
    .map((entry) => entry.trim())
    .filter(Boolean);
}
