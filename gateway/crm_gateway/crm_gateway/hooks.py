"""CRM Message Gateway — Frappe app for multi-tenant omni-channel chat CRM."""

app_name = "crm_gateway"
app_title = "CRM Gateway"
app_publisher = "OpenFang"
app_description = "Multi-tenant message gateway integration with Frappe CRM"
app_email = "dev@openfang.io"
app_license = "MIT"
required_apps = []

# DocTypes
fixtures = []

# Website
website_route_rules = []

# Scheduled Tasks
scheduler_events = {
    "cron": {
        "*/5 * * * *": [
            "crm_gateway.api.gateway.sync_accounts_status",
        ],
    },
}

# Permissions
has_permission = {}

# Document Events
doc_events = {}

# Override standard DocType classes
override_doctype_class = {}
