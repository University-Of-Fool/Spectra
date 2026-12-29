import { useContext, useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import { toast } from "sonner"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import {
    Select,
    SelectContent,
    SelectGroup,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select"
import { Textarea } from "@/components/ui/textarea"
import { LANGS } from "../../components/languages.ts"
import { shareUrl } from "../../url.ts"
import { wfetch } from "../fetch.ts"
import { AccountCtx } from "../main.tsx"
import { FinishedCard } from "./FinishedCard.tsx"
import { Turnstile } from "./Turnstile.tsx"

export function AreaPasteBin() {
    const [path, setPath] = useState("")
    const [random, setRandom] = useState(true)
    const [highlight, setHighlight] = useState("text")
    const [title, setTitle] = useState("")
    const [content, setContent] = useState("")
    const [expires, setExpires] = useState("604800")
    const [maxvisit, setMaxvisit] = useState(0)
    const [password, setPassword] = useState("")
    const [finalUrl, setFinalUrl] = useState("")
    const [failedMessage, setFailedMessage] = useState("")
    const [turnstileToken, setTurnstileToken] = useState("")
    const context = useContext(AccountCtx)
    const { t } = useTranslation(["dashboard", "languages"])

    // 消费通过 Ctrl-V 粘贴的文本
    useEffect(() => {
        if (context.pasteText) {
            setContent(context.pasteText)
            context.setPasteText("")
        }
    }, [context.pasteText])

    // 同步当前是否已有文本，供 main 判断是否允许 Ctrl-V 覆盖
    useEffect(() => {
        context.setHasTextContent(content.length > 0)
    }, [content])

    async function handleUpload() {
        const body = {
            item_type: "Code",
            data: content,
            expires_at:
                expires === "permanent"
                    ? undefined
                    : new Date(
                          Date.now() + parseInt(expires, 10) * 1000,
                      ).toISOString(),
            max_visits: maxvisit || undefined,
            password: password || undefined,
            extra_data: JSON.stringify({
                title,
                language: highlight,
            }),
        }
        const uploadPath = `/api/item/${encodeURIComponent(random ? "__RANDOM__" : path)}`
        let query = ""
        if (context.value.turnstile_enabled && !context.value.isLoggedIn) {
            query = `?turnstile-token=${turnstileToken}`
        }
        const resp = await wfetch(uploadPath + query, {
            method: "POST",
            body: JSON.stringify(body),
            headers: {
                "Content-Type": "application/json",
            },
            credentials: "include",
        })
        const data = await resp.json()
        if (resp.status === 200 && data.success) {
            setFailedMessage("")
            context.sharedListUpdTrigger(context.sharedListUpd + 1)
            const url = shareUrl(data.payload.short_path)
            setFinalUrl(url)
            return
        }
        if (resp.status === 409) {
            setFailedMessage(t("common.failed_msg.conflict"))
            return
        }
        setFailedMessage(
            t("common.failed_msg.unknown", {
                reason: `${resp.status} ${data.payload}`,
            }),
        )
    }

    const selectItems = Object.keys(LANGS).map((key) => (
        <SelectItem value={key} key={key}>
            {t(LANGS[key].displayName, { ns: "languages" })}
        </SelectItem>
    ))
    return (
        <div className="flex flex-col items-center">
            <div className="font-thin dark:font-light text-2xl mt-18 md:mt-6 mb-12">
                {t("pastebin.title")}
            </div>

            {finalUrl === "" && (
                <>
                    <div className="flex gap-2 items-center w-full md:w-auto mx-4 md:mx-0 justify-center">
                        <div className="opacity-50">
                            {window.location.origin}/
                        </div>
                        <Input
                            disabled={random}
                            value={random ? t("common.[random]") : path}
                            onChange={(e) => setPath(e.currentTarget.value)}
                            className="w-18 md:w-auto"
                        />
                        <div className="flex items-center gap-2 ml-2">
                            <Checkbox
                                checked={random}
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
                                    setRandom(!!checked)
                                }}
                                id="terms"
                            />
                            <Label className="text-nowrap" htmlFor="terms">
                                {t("common.random")}
                            </Label>
                        </div>
                    </div>
                    <div className="w-full md:w-150 mt-4 px-8 md:mx-0">
                        <div className="flex gap-4 mt-4">
                            <div className="flex-3">
                                <div className="mb-2 text-sm">
                                    {t("pastebin.title_field")}
                                </div>
                                <Input
                                    placeholder={t(
                                        "pastebin.title_placeholder",
                                    )}
                                    value={title}
                                    onChange={(e) =>
                                        setTitle(e.currentTarget.value)
                                    }
                                />
                            </div>
                            <div className="flex-1">
                                <div className="mb-2 text-sm">
                                    {t("pastebin.syntax_highlight")}
                                </div>
                                <Select
                                    value={highlight}
                                    onValueChange={setHighlight}
                                >
                                    <SelectTrigger className={"w-full"}>
                                        <SelectValue
                                            placeholder={t(
                                                "pastebin.syntax_highlight",
                                            )}
                                        />
                                    </SelectTrigger>
                                    <SelectContent>
                                        <SelectGroup>{selectItems}</SelectGroup>
                                    </SelectContent>
                                </Select>
                            </div>
                        </div>

                        <div className="mt-4">
                            <div className="mb-2 text-sm">
                                {t("pastebin.content")}
                            </div>
                            <Textarea
                                rows={10}
                                value={content}
                                onChange={(e) =>
                                    setContent(e.currentTarget.value)
                                }
                            />
                        </div>

                        <div className="flex items-center justify-center mt-4 gap-4">
                            <div className="flex-1">
                                <div className="mb-2 text-sm">
                                    {t("common.invalid_after")}
                                </div>
                                <Select
                                    value={expires}
                                    onValueChange={setExpires}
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
                                    type="number"
                                    min={0}
                                    value={maxvisit || ""}
                                    onChange={(e) =>
                                        setMaxvisit(
                                            Number(e.currentTarget.value) || 0,
                                        )
                                    }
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
                                value={password}
                                onChange={(e) =>
                                    setPassword(e.currentTarget.value)
                                }
                                placeholder={t("common.password_placeholder")}
                            />
                        </div>
                        <Turnstile onVerify={setTurnstileToken} />

                        <div className="flex gap-4 mt-8">
                            <Button
                                className="flex-1"
                                variant="outline"
                                onClick={() =>
                                    context.handleTabClick("operation")
                                }
                            >
                                {t("common.cancel")}
                            </Button>
                            <Button
                                className="flex-5"
                                onClick={() => handleUpload()}
                                disabled={content.length === 0}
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
                    </div>
                </>
            )}
            <FinishedCard
                className={
                    "mt-8 w-full md:w-150 flex flex-col items-center px-8 md:px-0"
                }
                finalUrl={finalUrl}
            />
        </div>
    )
}
