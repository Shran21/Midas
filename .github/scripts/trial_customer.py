"""A customer leaves an installed server: everything of it is handed over, then deleted for good."""

import datetime
import json
import time


def leave(tool, refused, read, output, sql, verify, say):
    """`tool` runs midas-setup, `refused` expects it to fail for a reason, `read` gives the text of a file
    on the server, `verify` are the arguments with which the log agrees with the outside copies."""
    identity = sql("SELECT id FROM midas.tenants")
    assert f"{identity}  Trial (" in tool("customer", "list"), tool("customer", "list")
    export = ["customer", "export", "--id", identity, "--output", output]
    tool(*export)
    rows = [json.loads(line) for line in read(output).splitlines()]
    tables = [row["table"] for row in rows]
    assert rows[0]["row"]["name"] == "Trial", rows[0]
    assert tables.count("devices") == int(sql("SELECT count(*) FROM midas.devices")), tables
    # The server is at work and may have logged more since.
    assert 0 < tables.count("tenant_audit") <= int(sql("SELECT count(*) FROM midas.tenant_audit")), tables
    assert "agent_credentials" not in tables, tables
    refused(export, "exists")

    yesterday = str(datetime.date.today() - datetime.timedelta(days=1))
    report = ["customer", "report", "--id", identity, "--days", "2", "--language", "en", "--from"]
    page = tool(*report, yesterday)
    assert page.startswith("# Record: Trial") and "What the server cannot know" in page, page
    for name in sql("SELECT name FROM midas.devices WHERE enrollment = 'active'").split():
        assert f"| {name} |" in page, page
    refused([*report, "yesterday"], "2027-02-01")

    delete = ["customer", "delete", "--id", identity, "--name"]
    refused([*delete, "Other"], "nothing was deleted")
    assert sql("SELECT count(*) FROM midas.tenants") == "1"
    tool(*verify)
    tool(*delete, "Trial")
    assert sql("SELECT (SELECT count(*) FROM midas.tenants) + (SELECT count(*) FROM midas.devices) "
               "+ (SELECT count(*) FROM midas.tenant_audit)") == "0"
    refused(verify, f"DELETED +{identity}")
    tool(*verify, "--deleted", identity)
    for _ in range(30):  # the server comes back after the deletion
        try:
            tool("check")
            break
        except Exception:
            time.sleep(1)
    say("a customer left: handed over, deleted, and told apart from a removed log")
