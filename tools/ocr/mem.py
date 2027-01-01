"""Peak memory and time over several scanned documents in one process."""
import os, resource, sys, time, glob
from common import *  # puts the packages of this repository on the path
import fast_pdf_extractor as f
import fast_pdf_extractor._ocr


def mb():
    return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss // 1024


def now():
    return int(open("/proc/self/statm").read().split()[1]) * os.sysconf("SC_PAGE_SIZE") >> 20


threads = int(os.environ.get("T", 8))
print("after import", mb())
for path in sys.argv[1:]:
    t = time.time(); c = time.process_time()
    d = f.extract(path, ocr=True, threads=threads)
    print(f"{os.path.basename(path)[:44]:44} pages {len(d.ocr_pages):3}  wall {time.time()-t:6.2f}s cpu {time.process_time()-c:6.2f}s  now {now():4} MB  peak {mb():4} MB")
