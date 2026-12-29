import { X } from "lucide-react"
import { useContext, useEffect, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { toast } from "sonner"
import { Button } from "@/components/ui/button.tsx"
import { Checkbox } from "@/components/ui/checkbox"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Progress } from "@/components/ui/progress"
import {
    Select,
    SelectContent,
    SelectGroup,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { cn } from "@/lib/utils.ts"
import { shareUrl } from "../../url.ts"
import { wfetch } from "../fetch.ts"
import { AccountCtx } from "../main.tsx"
import { FinishedCard } from "./FinishedCard.tsx"
import { Turnstile } from "./Turnstile.tsx"

export function AreaFileShare() {
    const context = useContext(AccountCtx)
    const [turnstileToken, setTurnstileToken] = useState("")
    const [progress, setProgress] = useState(0)
    const [finalUrl, setFinalUrl] = useState("")
    const [selectedFiles, setSelectedFiles] = useState<File[]>([])
    const [isDragging, setIsDragging] = useState(false)
    const fileInputRef = useRef<HTMLInputElement>(null)
    const [failedMessage, setFailedMessage] = useState("")
    const xhrStates = {
        aborted: useState(false),
        url: useRef(""),
        xhr: useRef<XMLHttpRequest>(null),
    }
    const { t } = useTranslation(["dashboard"])

    // 消费通过 Ctrl-V 粘贴的文件
    useEffect(() => {
        if (context.pasteFile) {
            const newFile = context.pasteFile
            setSelectedFiles((prev) => {
                const isDuplicate = prev.some(
                    (selected) =>
                        selected.name === newFile.name &&
                        selected.size === newFile.size &&
                        selected.lastModified === newFile.lastModified,
                )
                return isDuplicate ? prev : [newFile]
            })
            context.setPasteFile(null)
        }
    }, [context.pasteFile])

    // 同步当前是否已有文件，供 main 判断是否允许 Ctrl-V 覆盖
    useEffect(() => {
        context.setHasFileContent(selectedFiles.length > 0)
    }, [selectedFiles])

    const references = {
        path: useRef(""),
        random: useState(true),
        expires: useRef("604800"),
        maxvisit: useRef(""),
        password: useRef(""),
        no_filename: useRef(false),
    }

    // 添加文件选择相关状态

    // 处理文件选择
    const handleFileSelect = (files: FileList | null) => {
        if (!files || files.length === 0) return

        // 只保留第一个文件（限制单个文件上传）
        const newFile = files[0]

        // 检查是否已选择相同文件
        const isDuplicate = selectedFiles.some(
            (selected) =>
                selected.name === newFile.name &&
                selected.size === newFile.size &&
                selected.lastModified === newFile.lastModified,
        )

        if (!isDuplicate) {
            setSelectedFiles([newFile]) // 替换现有文件而不是添加
        }
    }
    // 处理点击选择文件
    const handleClickSelect = () => {
        fileInputRef.current?.click()
    }
    // 处理拖拽事件
    const handleDragEnter = (e: React.DragEvent<HTMLDivElement>) => {
        e.preventDefault()
        setIsDragging(true)
    }
    const handleDragLeave = (e: React.DragEvent<HTMLDivElement>) => {
        e.preventDefault()
        setIsDragging(false)
    }
    const handleDragOver = (e: React.DragEvent<HTMLDivElement>) => {
        e.preventDefault()
        setIsDragging(true)
    }
    const handleDrop = (e: React.DragEvent<HTMLDivElement>) => {
        e.preventDefault()
        setIsDragging(false)
        if (e.dataTransfer) handleFileSelect(e.dataTransfer.files)
    }
    // 移除选中的文件
    const removeFile = (index: number) => {
        setSelectedFiles((prev) => prev.filter((_, i) => i !== index))
    }
    // 格式化文件大小
    const formatFileSize = (bytes: number): string => {
        if (bytes < 1024) return `${bytes} B`
        if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
        return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
    }

    // 处理上传
    const handleUpload = async () => {
        if (selectedFiles.length === 0) return
        const body = {
            item_type: "File",
            data: "none",
            expires_at:
                references.expires.current === "permanent"
                    ? undefined
                    : new Date(
                          Date.now() +
                              parseInt(references.expires.current, 10) * 1000,
                      ).toISOString(),
            max_visits: parseInt(references.maxvisit.current, 10) || undefined,
            password: references.password.current || undefined,
            extra_data: references.no_filename.current
                ? undefined
                : selectedFiles[0].name,
        }

        let path = `/api/item/${encodeURIComponent(references.random[0] || !context.value.isLoggedIn ? "__RANDOM__" : references.path.current)}`
        if (context.value.turnstile_enabled && !context.value.isLoggedIn) {
            path += `?turnstile-token=${turnstileToken}`
        }
        const resp = await wfetch(path, {
            method: "POST",
            body: JSON.stringify(body),
            headers: {
                "Content-Type": "application/json",
            },
            credentials: "include",
        })

        const data = await resp.json()

        if (resp.status !== 200) {
            if (resp.status === 409) {
                setFailedMessage(t("common.failed_msg.conflict"))
            } else {
                setFailedMessage(
                    t("common.failed_msg.unknown", {
                        reason: `${resp.status} ${data.payload}`,
                    }),
                )
            }
            return
        }
        setFailedMessage("")

        setProgress(10)
        const formData = new FormData()
        formData.append("file", selectedFiles[0])
        try {
            await new Promise<void>((resolve, reject) => {
                const xhr = new XMLHttpRequest()
                xhrStates.xhr.current = xhr
                xhrStates.url.current = `/api/item/${encodeURIComponent(data.payload.short_path)}`
                // 监听上传进度事件
                xhr.upload.addEventListener("progress", (event) => {
                    if (event.lengthComputable) {
                        // 计算上传进度百分比（从10%到95%）
                        const uploadPercent =
                            10 + (event.loaded / event.total) * 75
                        setProgress(Math.min(Math.round(uploadPercent), 95))
                    }
                })

                // 监听完成事件
                xhr.addEventListener("load", () => {
                    setProgress(100)
                    if (xhr.status === 200) {
                        resolve()
                    } else {
                        reject(
                            new Error(
                                `Upload failed with status: ${xhr.status}`,
                            ),
                        )
                    }
                })

                // 监听错误事件
                xhr.addEventListener("error", () => {
                    reject(new Error("Network error occurred"))
                })

                // 初始化请求
                xhr.open(
                    "POST",
                    `/api/file/${encodeURIComponent(data.payload.short_path)}`,
                )
                xhr.withCredentials = true // 包含凭证
                xhr.send(formData)
            })
        } catch (e) {
            toast.error(t("common.failed_msg.unknown", { reason: `${e}` }))
            console.error(e)
            return
        }
        const url = shareUrl(data.payload.short_path)
        context.sharedListUpdTrigger(context.sharedListUpd + 1)
        setFinalUrl(url)
    }

    return (
        <div className="flex flex-col items-center">
            <div className="font-thin dark:font-light text-2xl mt-18 md:mt-6 mb-12">
                {t("file_share.title")}
            </div>

            {progress === 0 && (
                <div className="flex gap-2 items-center w-full md:w-auto mx-4 md:mx-0 justify-center">
                    <div className="opacity-50">{window.location.origin}/</div>

                    <Input
                        onInput={(e) => {
                            references.path.current =
                                (e.target as HTMLInputElement)?.value || ""
                        }}
                        disabled={references.random[0]}
                        value={
                            references.random[0]
                                ? t("common.[random]")
                                : references.path.current
                        }
                        className="w-18 md:w-auto"
                    />
                    <div className="flex items-center gap-2 ml-2">
                        <Checkbox
                            checked={references.random[0]}
                            onCheckedChange={(checked) => {
                                if (context.value.loading) return
                                if (
                                    !context.value.isLoggedIn &&
                                    context.value.turnstile_enabled
                                ) {
                                    toast.error(
                                        t(
                                            "common.failed_msg.guest_avoid_random",
                                        ),
                                    )
                                    return
                                }

                                // checked: boolean|"indeterminate"
                                references.random[1](!!checked)
                            }}
                            id="terms"
                            defaultChecked
                        />
                        <Label className="text-nowrap" htmlFor="terms">
                            {t("common.random")}
                        </Label>
                    </div>
                </div>
            )}

            <div className="w-full md:w-150 mt-4 px-8 md:mx-0">
                {progress === 0 && (
                    <>
                        <div className="mt-4 mb-2 text-sm">
                            {t("file_share.choose_file")}
                        </div>

                        {/* 文件选择区域 */}
                        {selectedFiles.length === 0 && (
                            <div
                                className={cn(
                                    "w-full h-40 border-2 border-border flex items-center justify-center transition-colors rounded-md",
                                    isDragging &&
                                        "border-foreground bg-foreground/30",
                                )}
                                onClick={handleClickSelect}
                                onDragEnter={handleDragEnter}
                                onDragLeave={handleDragLeave}
                                onDragOver={handleDragOver}
                                onDrop={handleDrop}
                            >
                                <div className="flex items-center justify-center opacity-50 text-sm">
                                    <span className="material-symbols-outlined mr-1">
                                        upload
                                    </span>
                                    <span className="text-center">
                                        {t(
                                            "file_share.choose_file_instruction",
                                        )}
                                    </span>
                                </div>
                            </div>
                        )}

                        {/* 隐藏的文件<input> */}
                        <input
                            type="file"
                            ref={fileInputRef}
                            className="hidden"
                            onChange={(e) =>
                                handleFileSelect(
                                    (e.target as HTMLInputElement).files,
                                )
                            }
                        />

                        {selectedFiles.length > 0 && (
                            <div className="mt-4">
                                <div className="space-y-2 max-h-40 overflow-y-auto pr-2">
                                    <div className="flex items-center justify-between p-2 border rounded-md">
                                        <div className="flex items-center space-x-2">
                                            <div className="w-8 h-8 bg-accent/20 rounded flex items-center justify-center">
                                                <span className="text-xs">
                                                    {selectedFiles[0].name
                                                        .split(".")
                                                        .pop()
                                                        ?.toUpperCase() ||
                                                        "FILE"}
                                                </span>
                                            </div>
                                            <div>
                                                <div className="text-sm truncate max-w-50">
                                                    {selectedFiles[0].name}
                                                </div>
                                                <div className="text-xs text-muted-foreground">
                                                    {formatFileSize(
                                                        selectedFiles[0].size,
                                                    )}
                                                </div>
                                            </div>
                                        </div>
                                        <Button
                                            variant="ghost"
                                            size="icon"
                                            onClick={() => removeFile(0)}
                                            className="h-8 w-8"
                                        >
                                            <X className="h-4 w-4" />
                                        </Button>
                                    </div>
                                </div>
                            </div>
                        )}

                        <div className="flex items-center justify-center mt-4 gap-4">
                            <div className="flex-1">
                                <div className="mb-2 text-sm">
                                    {t("common.invalid_after")}
                                </div>
                                <Select
                                    defaultValue="604800"
                                    onValueChange={(value) => {
                                        references.expires.current = value
                                    }}
                                >
                                    <SelectTrigger className={"w-full"}>
                                        <SelectValue placeholder="有效时长" />
                                    </SelectTrigger>
                                    <SelectContent>
                                        <SelectGroup>
                                            <SelectItem value="3600">
                                                {t("common.hour", { count: 1 })}
                                            </SelectItem>
                                            <SelectItem value="28800">
                                                {t("common.hour", { count: 8 })}
                                            </SelectItem>
                                            <SelectItem value="86400">
                                                {t("common.day", { count: 1 })}
                                            </SelectItem>
                                            <SelectItem value="604800">
                                                {t("common.day", { count: 7 })}
                                            </SelectItem>
                                            <SelectItem value="1209600">
                                                {t("common.day", { count: 14 })}
                                            </SelectItem>
                                            <SelectItem value="permanent">
                                                {t("common.never")}
                                            </SelectItem>
                                        </SelectGroup>
                                    </SelectContent>
                                </Select>
                            </div>

                            <div className="flex-1">
                                <div className="mb-2 text-sm">
                                    {t("common.max_visits")}
                                </div>
                                <Input
                                    onInput={(e) => {
                                        references.maxvisit.current =
                                            (e.target as HTMLInputElement)
                                                .value || ""
                                    }}
                                    type={"number"}
                                    min={0}
                                    placeholder={t(
                                        "common.max_visits_placeholder",
                                    )}
                                />
                            </div>
                        </div>

                        <div className="mt-4">
                            <div className="mb-2 text-sm">
                                {t("common.password")}
                            </div>
                            <Input
                                onInput={(e) => {
                                    references.password.current =
                                        (e.target as HTMLInputElement).value ||
                                        ""
                                }}
                                placeholder={t("common.password_placeholder")}
                            />
                        </div>

                        <div className="mt-8 flex items-center border border-border rounded-md p-4 shadow-sm">
                            <div className={"mr-2"}>
                                <Label htmlFor="inline-mode">
                                    {t("file_share.inline_mode")}
                                </Label>
                                <div className={"mt-1.5 opacity-50 text-xs"}>
                                    {t("file_share.inline_mode_desc")}
                                </div>
                            </div>
                            <Switch
                                className={"ml-auto"}
                                id="inline-mode"
                                onCheckedChange={(checked) => {
                                    references.no_filename.current = checked
                                }}
                            />
                        </div>
                        <Turnstile
                            onVerify={(token) => setTurnstileToken(token)}
                        />

                        <div className={"flex gap-4 mt-8"}>
                            <Button
                                className={"flex-1"}
                                variant={"outline"}
                                onClick={() =>
                                    context.handleTabClick("operation")
                                }
                            >
                                {t("common.cancel")}
                            </Button>
                            <Button
                                className={"flex-5"}
                                onClick={handleUpload}
                                disabled={
                                    selectedFiles.length === 0 ||
                                    context.value.loading ||
                                    (!context.value.isLoggedIn &&
                                        (!context.value.turnstile_enabled ||
                                            turnstileToken === ""))
                                }
                            >
                                {t("common.upload")}
                            </Button>
                        </div>
                        {failedMessage !== "" && (
                            <div
                                className={
                                    "text-red-700 mt-4 text-sm text-center"
                                }
                            >
                                {failedMessage}
                            </div>
                        )}
                    </>
                )}

                {progress !== 0 && finalUrl === "" && (
                    <div
                        className={
                            "flex items-center justify-center flex-col mt-8"
                        }
                    >
                        <div className={"mb-2 opacity-75"}>
                            {xhrStates.aborted[0]
                                ? t("file_share.progress.aborted")
                                : t("file_share.progress.ongoing")}
                        </div>
                        <div
                            className={
                                "flex flex-row w-full mt-4 items-center justify-center"
                            }
                        >
                            <Progress
                                value={progress}
                                className="w-full h-2 mr-4"
                            />
                            <span className={"text-center text-sm mr-2"}>
                                {progress}%
                            </span>
                        </div>
                        {xhrStates.aborted[0] ? (
                            <Button
                                className={"mt-8 w-full"}
                                variant={"outline"}
                                onClick={() => {
                                    context.handleTabClick("operation")
                                }}
                            >
                                {t("common.back")}
                            </Button>
                        ) : (
                            <Button
                                className={"mt-8 w-full"}
                                variant={"outline"}
                                onClick={async () => {
                                    xhrStates.xhr.current?.abort()
                                    xhrStates.aborted[1](true)
                                    try {
                                        const resp = await fetch(
                                            xhrStates.url.current,
                                            {
                                                method: "DELETE",
                                                credentials: "include",
                                            },
                                        )
                                        const data = await resp.json()
                                        if (!data.success) {
                                            toast.error(
                                                t(
                                                    "file_share.error_msg.cancel_failed",
                                                ),
                                            )
                                        }
                                    } catch (e) {
                                        console.error(e)
                                        toast.error(
                                            t(
                                                "file_share.error_msg.cancel_failed_unknown_reason",
                                            ),
                                        )
                                    }
                                }}
                            >
                                {t("common.cancel")}
                            </Button>
                        )}
                    </div>
                )}
            </div>
            <FinishedCard
                className={
                    "mt-8 w-full md:w-150 flex flex-col items-center px-8 md:px-0"
                }
                finalUrl={finalUrl}
            />
        </div>
    )
}
