import {
	Activity, ArrowRight, ArrowUpRight, Boxes, Check, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDashed, CircleDot, CircleSlash, CircleX,
	Copy, CornerDownRight, Download, File, GitCommitHorizontal, Globe, Hammer, Languages, LogOut, MessageSquare, Moon, Package, Play, Plus,
	RotateCw, Search, Server, Shuffle, Sparkles, Square, Sun, Trash2, Upload, Wrench
} from "lucide";
import { icons } from "@/utils/lucide/index.js";

/** Every icon the app draws, 16px with Linear's thinner stroke. */
export const Icons = Object.fromEntries(Object.entries(icons({
	Activity, ArrowRight, ArrowUpRight, Boxes, Check, ChevronRight, Circle, CircleAlert, CircleCheck, CircleDashed, CircleDot, CircleSlash, CircleX,
	Copy, CornerDownRight, Download, File, GitCommitHorizontal, Globe, Hammer, Languages, LogOut, MessageSquare, Moon, Package, Play, Plus,
	RotateCw, Search, Server, Shuffle, Sparkles, Square, Sun, Trash2, Upload, Wrench
})).map(([name, draw]) => [name, (props = {}) => draw({ "stroke-width": "1.6", ...props })]));
