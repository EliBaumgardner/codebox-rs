"""Mac operator. Drive a frozen CLI study through the independent search decision."""
from __future__ import annotations
import argparse
from pathlib import Path
import shlex
import subprocess
import sys

HOST=Path(__file__).with_name("luna")/"cli_host.py"


def steps(root,ssh,stage="prepare",study="study"):
    """Return only commands whose prerequisites the runner checks at execution time."""
    if not str(root).startswith("/") or study not in ("study","measured","inventory"):
        raise ValueError("use a frozen evaluator directory")
    if study!="study" and stage not in ("analyze","compare","decide"):
        raise ValueError("only the evidence stages support an extension")
    def remote(command,live=False):
        payload="cd "+shlex.quote(str(root))+" && exec python3 -u "+command
        shell=shlex.join(["sudo","-n","-u","evaluator","-H","bash","-c",payload])
        args=["ssh","-T","-o","BatchMode=yes","-o","ServerAliveInterval=15",
              "-o","ServerAliveCountMax=8",ssh,shell]
        return [sys.executable,str(HOST),*args] if live else args
    analysis="inventory-analysis" if study=="inventory" else "analysis"
    analyzer="luna_inventory.py" if study=="inventory" else "advance_luna.py"
    sequence=[
        ("prepare",remote("-m luna qualify study")),
        ("probe",remote("-m luna.cli_study probe study",True)),
        ("run",remote("-m luna.cli_study run study",True)),
        ("analyze",remote(analyzer+" "+study+" "+analysis)),
        ("compare",remote("luna_change.py "+study+" "+analysis+" change",True)),
        ("decide",remote("luna_decision.py "+study+" "+analysis+" change")),
    ]
    return sequence[[k for k,_ in sequence].index(stage):]


def run(commands):
    for stage,command in commands:
        print("Starting "+stage,flush=True)
        subprocess.run(command,check=True)
        print("Finished "+stage,flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ssh",help="configured operator SSH destination")
    parser.add_argument("root",help="absolute evaluator snapshot path containing plan and binary")
    parser.add_argument("--stage",choices=["prepare","probe","run","analyze","compare","decide"],default="prepare")
    parser.add_argument("--study",choices=["study","measured","inventory"],default="study")
    opts=parser.parse_args()
    if opts.ssh.startswith("-"):
        parser.error("expected SSH destination")
    run(steps(opts.root,opts.ssh,opts.stage,opts.study))
