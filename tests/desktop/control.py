"""TEMPORARY: what the hosted machine does without OpenPly."""
import subprocess, sys, time
from installed import mark, stockfish

mode = sys.argv[1]
mark("start " + mode)
if mode == "engine":
    stockfish()
    p = subprocess.Popen(["engines/stockfish.exe"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    p.stdin.write("setoption name Threads value 2\nsetoption name Hash value 512\nposition startpos moves f2f3 e7e5\ngo movetime 45000\n")
    p.stdin.flush()
    time.sleep(46)
    p.stdin.write("quit\n"); p.stdin.close(); p.wait(30)
    mark("engine quit")
else:
    time.sleep(50)
for n in range(6):
    time.sleep(12)
    mark(f"alive {12 * (n + 1)}s after")
