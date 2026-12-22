import {
  File,
  FileArchive,
  FileAudio,
  FileImage,
  FileText,
  FileVideo,
  type LucideIcon,
} from "lucide-react-native";

const KINDS: [LucideIcon, string[]][] = [
  [FileImage, ["jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "svg", "avif"]],
  [FileVideo, ["mp4", "mov", "mkv", "webm", "avi", "m4v", "3gp"]],
  [FileAudio, ["mp3", "m4a", "aac", "wav", "flac", "ogg", "opus"]],
  [FileArchive, ["zip", "rar", "7z", "tar", "gz", "tgz", "xz", "apk"]],
  [
    FileText,
    ["pdf", "txt", "md", "doc", "docx", "rtf", "odt", "xls", "xlsx", "csv", "ppt", "pptx"],
  ],
];

function ext(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

/** An icon for a file name's type, from its extension. */
export function fileIcon(name: string): LucideIcon {
  const e = ext(name);
  return KINDS.find(([, exts]) => exts.includes(e))?.[0] ?? File;
}

/** Whether a file name looks like a photo or picture. */
export function isImage(name: string): boolean {
  return KINDS[0]![1].includes(ext(name));
}
