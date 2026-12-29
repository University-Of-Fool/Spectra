export function sharePath(shortPath: string) {
    return `/${encodeURIComponent(shortPath)}`
}

export function shareUrl(shortPath: string) {
    return `${window.location.origin}${sharePath(shortPath)}`
}
