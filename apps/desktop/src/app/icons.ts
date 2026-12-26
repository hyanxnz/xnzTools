import {
  ArrowsLeftRight, ArrowsOutSimple, Barcode, BracketsCurly, Broadcast, Browser, Calculator, Calendar, ChartPieSlice, Circuitry,
  ClockCounterClockwise, Code, Columns, Copy, Crop, CurrencyCircleDollar, Database, Drop, Eraser, Eyedropper, FadersHorizontal,
  FileArchive, FileDashed, FileHtml, FileLock, FilePdf, FileMagnifyingGlass, FileText, FileZip, Files, FilmSlate, FilmStrip, Fingerprint,
  FlowArrow, FolderOpen, FolderSimpleDashed, Folders, FrameCorners, Funnel, Gauge, Gif, Globe, Gradient, GridFour, GridNine, Hash, IdentificationCard,
  Image, ImageSquare, Images, Info, Key, LineSegments, Link, ListBullets, ListNumbers, LockOpen, LockSimple, MagicWand, MagnifyingGlass, Metronome,
  Microphone, MusicNotes, Network, NumberCircleOne, Palette, Password, Pulse, QrCode, Quotes, Record, Resize, Rewind, Rows,
  Ruler, Scan, Scissors, ShareNetwork, ShieldCheck, Signature, SlidersHorizontal, SpeakerHigh, SpeakerSlash, SplitHorizontal, SquaresFour,
  Stack, Stamp, Subtitles, Swatches, Table, Tag, Textbox, TextAa, TextAlignLeft, TextT, Timer, Translate, TreeStructure, UserList,
  VideoCamera, WaveSawtooth, Waveform, WifiHigh, type Icon,
} from "@phosphor-icons/react";
import type { Category } from "@/lib/types";

export const CATEGORY_ICON: Record<Category, Icon> = {
  image: Image, video: FilmStrip, audio: Waveform, pdf: FilePdf, files: FolderOpen, dev: BracketsCurly, text: TextT,
  design: Swatches, network: Broadcast, general: SquaresFour,
};

/** Tools without an entry use their category's icon. */
const TOOL_ICON: Record<string, Icon> = {
  "image.convert": ArrowsLeftRight, "image.compress": Gauge, "image.resize": Resize, "image.crop": Crop, "image.rotate": ClockCounterClockwise,
  "image.strip": Eraser, "image.metadata": Info, "image.watermark": Stamp, "image.icon": Browser, "image.adjust": SlidersHorizontal,
  "image.canvas": FrameCorners, "image.slices": GridNine, "image.sheet": GridFour, "image.animate": Gif, "image.platform": ShareNetwork,
  "image.palette": Palette, "image.compare": Columns, "image.colorblind": Eyedropper, "image.ocr": Scan, "svg.optimize": LineSegments,
  "svg.render": ImageSquare,
  "video.convert": ArrowsLeftRight, "video.compress": Gauge, "video.trim": Scissors, "video.join": FilmSlate, "video.audio": MusicNotes,
  "video.mute": SpeakerSlash, "video.gif": Gif, "video.speed": Metronome, "video.resize": Resize, "video.crop": Crop,
  "video.rotate": ClockCounterClockwise, "video.frames": Images, "video.subtitles": Subtitles, "video.sheet": GridFour, "video.platform": ShareNetwork,
  "media.info": Info,
  "audio.convert": ArrowsLeftRight, "audio.trim": Scissors, "audio.join": Stack, "audio.normalize": FadersHorizontal, "audio.volume": SpeakerHigh,
  "audio.reverse": Rewind, "audio.speed": Metronome, "audio.silence": SpeakerSlash, "audio.denoise": WaveSawtooth, "audio.tags": Tag,
  "audio.record": Microphone,
  "pdf.merge": Stack, "pdf.split": SplitHorizontal, "pdf.extract": Files, "pdf.organize": SquaresFour, "pdf.rotate": ClockCounterClockwise,
  "pdf.compress": Gauge, "pdf.from_images": Images, "pdf.to_images": Image, "pdf.text": FileText, "pdf.watermark": Stamp,
  "pdf.page_numbers": NumberCircleOne, "pdf.nup": Columns, "pdf.protect": FileLock, "pdf.unlock": LockOpen, "pdf.metadata": Tag,
  "pdf.info": Info, "pdf.extract_images": ImageSquare, "pdf.ocr": Scan,
  "files.rename": Textbox, "files.duplicates": Copy, "files.compare": Columns, "files.compare_folders": Folders, "files.organize": TreeStructure,
  "files.archive": FileZip, "files.extract": FileArchive, "files.split": Scissors, "files.join": Stack, "files.checksum": ShieldCheck,
  "files.checksum_file": Signature, "files.disk_usage": ChartPieSlice, "files.encoding": Translate, "files.info": Info, "files.empty": FolderSimpleDashed,
  "files.encrypt": LockSimple, "files.decrypt": LockOpen, "files.timestamps": Calendar, "files.listing": ListBullets, "dev.base64_file": FileDashed,
  "dev.json": BracketsCurly, "dev.data": ArrowsLeftRight, "dev.json_query": Funnel, "dev.json_types": Code, "dev.xml": Code, "dev.sql": Database,
  "dev.base64": Hash, "dev.url": Link, "dev.url_parts": Link, "dev.entities": FileHtml, "dev.escape": Quotes, "dev.hash": Fingerprint,
  "dev.uuid": Key, "dev.jwt": Key, "dev.regex": MagnifyingGlass, "dev.number_base": Circuitry, "dev.timestamp": Timer, "dev.cron": Calendar,
  "dev.markdown": FileText, "dev.csv": Table, "dev.fake": UserList, "dev.unicode": TextAa, "dev.format": MagicWand,
  "text.stats": ListNumbers, "text.case": TextAa, "text.lines": Rows, "text.filter": Funnel, "text.replace": MagnifyingGlass, "text.clean": Eraser,
  "text.extract": FileMagnifyingGlass, "text.list": ListBullets, "text.wrap": TextAlignLeft, "text.slug": Link, "text.codes": Circuitry,
  "text.lorem": TextAlignLeft, "text.merge": UserList, "text.diff": Columns,
  "design.color_picker": Eyedropper, "design.color": Drop, "design.palette": Palette, "design.gradient": Gradient, "design.contrast": TextAa,
  "design.fonts": TextT, "design.ratio": ArrowsOutSimple, "design.shadow": Copy,
  "net.status": WifiHigh, "net.public_ip": Globe, "net.ping": Pulse, "net.dns": Network, "net.diagnose": Pulse, "net.port": Circuitry,
  "net.http": Browser, "net.cidr": Network, "system.info": Circuitry,
  "general.password": Password, "general.qr": QrCode, "general.barcode": Barcode, "general.scan": Scan, "general.units": Ruler,
  "general.calculator": Calculator, "general.dates": Calendar, "general.timezones": Globe, "general.timer": Timer, "general.spell_number": NumberCircleOne,
  "general.percent": Calculator, "br.documents": IdentificationCard, "br.pix": CurrencyCircleDollar,
};

export const iconOf = (id: string, category: Category): Icon => TOOL_ICON[id] ?? CATEGORY_ICON[category];
export { FlowArrow, Record, VideoCamera };
