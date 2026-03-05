"""CRM Tenant — multi-tenant master data with gateway sync."""

import frappe
from frappe.model.document import Document
import requests
import json


class CRMTenant(Document):
    """Represents a tenant in the CRM Message Gateway.
    
    On insert, creates the tenant in the Rust gateway via REST API
    and stores the returned gateway_tenant_id and api_key.
    """

    def before_insert(self):
        """Create tenant in the Rust gateway."""
        if not self.gateway_tenant_id:
            self._create_in_gateway()

    def _create_in_gateway(self):
        """Call the Rust gateway API to create this tenant."""
        gateway_url = self.gateway_url or "http://localhost:8080"
        try:
            resp = requests.post(
                f"{gateway_url}/api/tenants",
                json={"name": self.tenant_name, "slug": self.slug},
                timeout=10,
            )
            resp.raise_for_status()
            data = resp.json()
            self.gateway_tenant_id = data["id"]
            self.api_key = data.get("api_key", "")
            frappe.logger().info(f"Tenant created in gateway: {data['id']}")
        except Exception as e:
            frappe.log_error(f"Gateway tenant creation failed: {e}")
            frappe.throw(f"Failed to create tenant in gateway: {e}")

    def on_update(self):
        """Sync updates to gateway if needed."""
        if not self.is_active and self.gateway_tenant_id:
            self._deactivate_in_gateway()

    def _deactivate_in_gateway(self):
        """Deactivate tenant in the Rust gateway."""
        gateway_url = self.gateway_url or "http://localhost:8080"
        try:
            resp = requests.post(
                f"{gateway_url}/api/tenants/{self.gateway_tenant_id}/deactivate",
                timeout=10,
            )
            resp.raise_for_status()
        except Exception as e:
            frappe.log_error(f"Gateway tenant deactivation failed: {e}")
