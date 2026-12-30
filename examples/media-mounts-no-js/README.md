# Declarative media mounts with JavaScript disabled

This app serves a generated final clip from a bounded directory shape and
renders it with the browser's native video player. Run the commands from
this directory with a Tre checkout that includes declarative media mounts.

```sh
tre doctor --env
tre build src/routes dist
tre serve dist 127.0.0.1:8080
```

Once the server is running, use a second terminal to create a silent test
clip with FFmpeg, then open <http://127.0.0.1:8080/> with JavaScript disabled.

```sh
run=runs/0123456789abcdef0123456789abcdef/v1
mkdir -p "$run"
ffmpeg -f lavfi -i color=c=seagreen:s=320x180:r=24 -t 2 -an \
  -c:v libx264 -pix_fmt yuv420p -movflags +faststart "$run/cut.mp4"
ffmpeg -i "$run/cut.mp4" -an -c:v libvpx -b:v 250k "$run/cut.webm"
printf '%s\n' '{"state":"intermediate"}' > "$run/plan.json"
```

```sh
file=http://127.0.0.1:8080/media/runs/0123456789abcdef0123456789abcdef/v1/cut.mp4
curl -I "$file"
curl -sD - -H 'Range: bytes=0-127' "$file" -o /dev/null
```

The HEAD response carries the full file length. The range request returns
206 and the selected 128 bytes. The mount allows `cut.webm`, `cut.mp4`, and
`poster.jpg`. The two video formats cover browsers with different codec support.
Intermediate files and directory listings are outside its allowlist.
Use application routes for media that requires per-user authorization.
