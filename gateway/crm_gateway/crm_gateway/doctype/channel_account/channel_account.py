"""Channel Account — manages channel accounts with gateway sync."""

import frappe
from frappe.model.document import Document
import requests
import json


class ChannelAccount(Document):
    """Represents a channel account (e.g., a Messenger page, Zalo OA).
    
    Syncs to the Rust gateway on create. Supports start/stop lifecycle.
    """

    def before_insert(self):
        """Register account in the Rust gateway."""
        tenant = frappe.get_doc("CRM Tenant", self.tenant)
        if not tenant.gateway_tenant_id:
            frappe.throw("Tenant is not synced to gateway yet")

        gateway_url = tenant.gateway_url or "http://localhost:8080"
        try:
            creds = json.loads(self.credentials_json) if self.credentials_json else {}
            resp = requests.post(
                f"{gateway_url}/api/tenants/{tenant.gateway_tenant_id}/accounts",
                json={
                    "channel_type": self.channel_type,
                    "account_name": self.account_name,
                    "credentials": creds,
                },
                timeout=10,
            )
            resp.raise_for_status()
            data = resp.json()
            self.gateway_account_id = data["id"]
            self.webhook_path = data.get("webhook_path", "")
            frappe.logger().info(f"Account registered in gateway: {data['id']}")
        except Exception as e:
            frappe.log_error(f"Gateway account creation failed: {e}")
            frappe.throw(f"Failed to register account in gateway: {e}")

    @frappe.whitelist()
    def start_adapter(self):
        """Start the channel adapter in the gateway."""
        tenant = frappe.get_doc("CRM Tenant", self.tenant)
        gateway_url = tenant.gateway_url or "http://localhost:8080"
        try:
            resp = requests.post(
                f"{gateway_url}/api/accounts/{self.gateway_account_id}/start",
                timeout=30,
            )
            resp.raise_for_status()
            self.status = "Active"
            self.save()
            frappe.msgprint(f"Adapter started for {self.account_name}")
        except Exception as e:
            self.status = "Error"
            self.save()
            frappe.throw(f"Failed to start adapter: {e}")

    @frappe.whitelist()
    def stop_adapter(self):
        """Stop the channel adapter in the gateway."""
        tenant = frappe.get_doc("CRM Tenant", self.tenant)
        gateway_url = tenant.gateway_url or "http://localhost:8080"
        try:
            resp = requests.post(
                f"{gateway_url}/api/accounts/{self.gateway_account_id}/stop",
                timeout=10,
            )
            resp.raise_for_status()
            self.status = "Inactive"
            self.save()
            frappe.msgprint(f"Adapter stopped for {self.account_name}")
        except Exception as e:
            frappe.throw(f"Failed to stop adapter: {e}")

    @frappe.whitelist()
    def send_message(self, recipient_id, text):
        """Send a message through this channel account."""
        tenant = frappe.get_doc("CRM Tenant", self.tenant)
        gateway_url = tenant.gateway_url or "http://localhost:8080"
        try:
            resp = requests.post(
                f"{gateway_url}/api/accounts/{self.gateway_account_id}/send",
                json={"recipient_platform_id": recipient_id, "text": text},
                timeout=10,
            )
            resp.raise_for_status()
            return resp.json()
        except Exception as e:
            frappe.throw(f"Failed to send message: {e}")
