"""One thing no call can do: what an operator does by hand in the database."""

import os
import subprocess

from two_copies import docker


def psql(query):
    if "TOS_DB" in os.environ:
        return docker("exec", os.environ["TOS_DB"], "psql", "-U", "postgres", "-d", "accounts", "-Atc", query)
    return subprocess.run(["psql", os.environ["ACCOUNTS_DATABASE_URL"], "-Atc", query], check=True, capture_output=True).stdout
