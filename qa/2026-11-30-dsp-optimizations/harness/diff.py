"""diff.py base_dir new_dir: per case, the difference of the two renders relative to the base's RMS."""
import sys, os, numpy as np
a, b = sys.argv[1:3]
for f in sorted(os.listdir(a)):
    x = np.fromfile(os.path.join(a, f), dtype='<f4').astype(np.float64); y = np.fromfile(os.path.join(b, f), dtype='<f4').astype(np.float64)
    d = y - x; rms = np.sqrt(np.mean(x * x)) + 1e-300
    if not d.any(): print(f"{f[:-4]:<22} identical"); continue
    print(f"{f[:-4]:<22} residual {20*np.log10(np.sqrt(np.mean(d*d))/rms+1e-300):8.1f} dB   peak diff {20*np.log10(np.abs(d).max()+1e-300):8.1f} dBFS   samples differing {100*np.mean(d!=0):5.1f} %")
