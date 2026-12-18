import pytest
from rrsi import selectors, selection
from test_rrsi import tasks, rows


@pytest.mark.parametrize("score,cost", [(1, 10), (0, 8), (3, 10), (3, 11)])
def test_control_is_original_fixed_look(score, cost):
    panel = tasks("dev", 12)
    data = rows(panel, dict(parent=(1, 10), child=(score, cost)))
    assert selectors.control(data, panel, 3, 0.05, 6) == selection.compare(
        data, "parent", "child", panel, 3, 0.05, 6
    )


@pytest.mark.parametrize("policy", selectors.POLICIES)
def test_contract(policy):
    panel = tasks("f", 40)

    def evaluate(score, cost=1, invalid=None, cap=0):
        for n in selectors.schedule(policy, len(panel)):
            data = rows(panel[:n], dict(parent=(1, 1), child=(score, cost)))
            if invalid:
                data[-1].update(invalid)

            def call():
                return selectors.decide(
                    policy,
                    data,
                    panel[:n],
                    3,
                    0.05,
                    6,
                    len(panel),
                    cap + 6 * (len(panel) - n),
                    [],
                    0.1,
                )

            report = call()
            assert report == call()
            if report["action"] != "request":
                return report

    assert evaluate(3)["nominate"]
    assert not evaluate(1)["nominate"]
    assert not evaluate(0)["nominate"]
    assert not evaluate(3, 2)["nominate"]
    assert not evaluate(3, invalid=dict(over_reference=True))["nominate"]
    for changes in [dict(tokens=None), dict(receipt=False), dict(hard_failure=True)]:
        with pytest.raises(ValueError):
            evaluate(3, invalid=changes)
    with pytest.raises(ValueError):
        evaluate(3, cap=-1000)
    panel[-1]["protected"] = True
    data = rows(panel, dict(parent=(1, 1), child=(3, 1)))
    for r in data:
        if r["task"] == panel[-1]["id"] and r["arm"] == "child":
            r.update(passed=False, status="fail")
    assert not selectors.decide(policy, data, panel, 3, 0.05, 6, 40, 0, [], 0.1)[
        "nominate"
    ]
    with pytest.raises(ValueError):
        selectors.decide(policy, data[:-1], panel, 3, 0.05, 6, 40, 0, [], 0.1)
