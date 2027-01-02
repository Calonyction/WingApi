# 等待旧进程释放会话锁，再更新程序和随包 CLI。
set -eu
case "${PWD##*/}" in .wingapi-update-*) ;; *) exit 1 ;; esac
[ -n "$WINGAPI_TARGET" ] && [ -d "$WINGAPI_TARGET" ] || exit 1
case "$WINGAPI_PARENT" in ""|0|*[!0-9]*) exit 1 ;; esac
while kill -0 "$WINGAPI_PARENT" 2>/dev/null; do sleep 0.2; done
stage=$PWD
target=$WINGAPI_TARGET
if [ -d WingApi.app ]; then
    [ -f "$target/Contents/MacOS/WingApi" ] || exit 1
    mv "$target" previous.app
    if ! mv WingApi.app "$target" || ! /usr/bin/open -n "$target"; then
        if [ -d "$target" ]; then mv "$target" WingApi.app; fi
        mv previous.app "$target"
        /usr/bin/open -n "$target"
    fi
else
    if [ -f setup.deb ]; then
        pkexec /usr/bin/dpkg -i "$stage/setup.deb" || exit_code=$?
    else
        [ -f WingApi/wingapi-desktop ] || exit 1
        mkdir previous
        for file in wingapi wingapi-desktop WingApi.svg Licenses; do
            if { [ ! -e "$target/$file" ] || mv "$target/$file" previous/; } &&
                mv "WingApi/$file" "$target/"; then
                continue
            fi
            for old in previous/*; do
                [ -e "$old" ] || continue
                name=${old##*/}
                if [ -e "$target/$name" ]; then mv "$target/$name" WingApi/; fi
                mv "$old" "$target/"
            done
            break
        done
    fi
    (cd "$HOME" && "$target/wingapi-desktop") &
fi
cd /
rm -rf "$stage"
exit "${exit_code:-0}"
