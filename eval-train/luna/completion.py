"""Evaluator-only outcome for an audited, independently regraded C++ delivery."""

from promotion.common import fingerprint, read
from . import controller, lifetime


def markers(path):
    lines = path.read_text(errors="replace").splitlines()
    return "example completed" in lines, "check completed" in lines


def assess(task, row, dest, image):
    status = row["status"]
    if status not in ("pass", "fail", "missing_edit") or bool(row["edits"]) != (
        status != "missing_edit"
    ):
        raise ValueError("incomplete functional evidence")
    output = dest / "output.jsonl"
    handoff = controller.completion(output)
    if handoff == "unparseable" or handoff != row["handoff"]:
        raise ValueError("native handoff drift")
    response = read(output).get("response")
    if handoff == "answered" and (
        not isinstance(response, str) or not response.strip()
    ):
        raise ValueError("empty native answer")
    public = False
    if status != "missing_edit":
        first = markers(dest / "verifier.log")
        second = markers(dest / "regrade.log")
        if first != second or (status == "pass" and first != (True, True)):
            raise ValueError("inconsistent check evidence")
        public = first[0]
    extra = None
    if status == "pass" and task == "analysis_handoff":
        extra = lifetime.audit(image, dest / "submission")
    issues = []
    if status != "pass":
        issues.append("missing_edit" if status == "missing_edit" else "failed_grade")
    if extra not in (None, "pass"):
        if extra in lifetime.FINDINGS:
            issues.append("retained_samples")
        elif extra in ("samples on failure", "incorrect failure delivery"):
            issues.append("invalid_failure_result")
        else:
            issues.append("unresolved_loader_check")
    if handoff != "answered":
        issues.append("incomplete_handoff")
    return dict(
        functional_grade=status,
        handoff=handoff,
        answer_digest=fingerprint(response),
        public_example=public,
        loader_check=extra,
        issues=issues,
        verified_delivery=not issues,
        review_answer=bool(issues) and handoff == "answered",
    )


def scored(row, checks):
    status = row["status"]
    if checks["functional_grade"] != status or row["passed"] is not (status == "pass"):
        raise ValueError("functional grade drift")
    if "unresolved_loader_check" in checks["issues"]:
        raise ValueError("unresolved loader verification")
    verified = checks["verified_delivery"]
    if verified is not (
        status == "pass" and not checks["issues"] and checks["handoff"] == "answered"
    ):
        raise ValueError("contradictory delivery evidence")
    if status == "pass" and not verified:
        status = "fail"
    return dict(row, **checks, status=status, passed=verified)
