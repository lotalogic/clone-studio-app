use framework "AppKit"
use scripting additions

on instanceKey()
    set matches to current application's NSRunningApplication's runningApplicationsWithBundleIdentifier:"com.apple.finder"
    if (matches's |count|()) = 0 then return ""
    set proc to matches's firstObject()
    return (proc's processIdentifier() as text) & ":" & (proc's launchDate()'s description() as text)
end instanceKey

on run argv
    if item 1 of argv is "open" then
        set dest to POSIX file (item 2 of argv) as alias
        tell application "/System/Library/CoreServices/Finder.app" to launch
        set ownerKey to my instanceKey()
        if ownerKey is "" then error "Finder is unavailable"
        tell application "/System/Library/CoreServices/Finder.app"
            set w to make new Finder window to dest
            set wid to id of w
            activate
        end tell
        return ownerKey & "/" & wid
    end if
    if my instanceKey() is not (item 2 of argv) then return "already_closed"
    set wid to (item 3 of argv) as integer
    tell application "/System/Library/CoreServices/Finder.app"
        if not (exists Finder window id wid) then return "already_closed"
        try
            close Finder window id wid
        on error number -1728
            -- It disappeared between the existence check and the close.
            return "already_closed"
        end try
    end tell
    return "closed"
end run
