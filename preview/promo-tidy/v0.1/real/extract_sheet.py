import cv2
import numpy as np
import sys

p = sys.argv[1]
out = sys.argv[2]
times = [float(x) for x in sys.argv[3:]] or [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.6, 4.3, 5.0, 5.7, 6.4, 7.5]
c = cv2.VideoCapture(p)
n = int(c.get(cv2.CAP_PROP_FRAME_COUNT))
fps = c.get(cv2.CAP_PROP_FPS)
print("frames", n, "fps", fps, "size", int(c.get(3)), int(c.get(4)))
imgs = []
for t in times:
    c.set(cv2.CAP_PROP_POS_FRAMES, min(n - 1, int(t * fps)))
    ok, f = c.read()
    if not ok:
        continue
    cv2.putText(f, f"{t:.2f}s", (24, 60), cv2.FONT_HERSHEY_SIMPLEX, 1.6, (0, 255, 255), 4)
    imgs.append(cv2.resize(f, (640, 360)))
cols = 3
rows = (len(imgs) + cols - 1) // cols
while len(imgs) < rows * cols:
    imgs.append(np.zeros_like(imgs[0]))
grid = np.vstack([np.hstack(imgs[i : i + cols]) for i in range(0, len(imgs), cols)])
cv2.imwrite(out, grid, [cv2.IMWRITE_JPEG_QUALITY, 92])
print("sheet", out)
