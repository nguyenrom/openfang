"""Gateway API — webhook receiver and sync functions.

This module provides:
1. A webhook endpoint that the Rust gateway calls to push events
2. Sync functions to periodically check account status
3. Utility functions for CRM agents to interact with the gateway
"""

import json
import frappe


@frappe.whitelist(allow_guest=True, methods=["POST"])
def webhook():
    """Receive events from the Rust gateway via RabbitMQ or direct webhook.
    
    The gateway publishes events to the `gateway.events` RabbitMQ queue.
    This endpoint can be called by a RabbitMQ consumer worker or directly.
    
    Event types:
    - message_received: New inbound message from a customer
    - message_sent: Outbound message sent
    - conversation_opened: New conversation started
    - conversation_closed: Conversation resolved/closed
    - contact_created: New contact discovered
    """
    data = frappe.request.get_json(silent=True)
    if not data:
        frappe.throw("No JSON body provided", frappe.ValidationError)

    event_type = data.get("type")
    if not event_type:
        frappe.throw("Missing 'type' field", frappe.ValidationError)

    handlers = {
        "message_received": _handle_message_received,
        "message_sent": _handle_message_sent,
        "conversation_opened": _handle_conversation_opened,
        "contact_created": _handle_contact_created,
    }

    handler = handlers.get(event_type)
    if handler:
        handler(data)
        frappe.db.commit()
        return {"status": "ok", "event": event_type}
    else:
        return {"status": "ignored", "event": event_type}


def _handle_message_received(data):
    """Process an inbound message from the gateway."""
    account_id = data.get("account_id")
    sender_platform_id = data.get("sender")
    content = data.get("content", "")
    channel = data.get("channel", "")
    timestamp = data.get("timestamp")

    # Find the channel account in Frappe
    account = frappe.get_all(
        "Channel Account",
        filters={"gateway_account_id": account_id},
        fields=["name", "tenant", "channel_type"],
        limit=1,
    )

    if not account:
        frappe.logger().warning(f"No Frappe account for gateway ID: {account_id}")
        return

    account = account[0]
    tenant = account.tenant

    # Find or create contact
    from crm_gateway.crm_gateway.doctype.chat_contact.chat_contact import ChatContact
    contact = ChatContact.find_or_create(
        tenant=tenant,
        channel=channel,
        platform_id=sender_platform_id,
    )

    # Find or create conversation
    conversation = _find_or_create_conversation(
        channel_account=account.name,
        contact=contact.name,
        platform_id=sender_platform_id,
    )

    # Create message record
    frappe.get_doc({
        "doctype": "Chat Message",
        "conversation": conversation.name,
        "direction": "Inbound",
        "content_type": "Text",
        "content": content,
        "sender_type": "Contact",
        "sender_name": contact.display_name,
    }).insert(ignore_permissions=True)

    # Update conversation
    conversation.last_message_at = timestamp or frappe.utils.now()
    conversation.last_message_preview = content[:100]
    conversation.message_count = (conversation.message_count or 0) + 1
    conversation.save(ignore_permissions=True)

    # Update contact last seen
    contact.last_seen_at = frappe.utils.now()
    contact.save(ignore_permissions=True)

    # Publish realtime event for CRM UI
    frappe.publish_realtime(
        "new_message",
        {
            "conversation": conversation.name,
            "contact": contact.display_name,
            "channel": channel,
            "content": content[:200],
            "timestamp": str(frappe.utils.now()),
        },
        after_commit=True,
    )


def _handle_message_sent(data):
    """Track outbound message sent by gateway."""
    # Already tracked when agent calls reply()
    pass


def _handle_conversation_opened(data):
    """Handle new conversation event."""
    # Already handled in _handle_message_received
    pass


def _handle_contact_created(data):
    """Handle new contact discovered event."""
    # Already handled in _handle_message_received
    pass


def _find_or_create_conversation(channel_account, contact, platform_id):
    """Find an open conversation or create a new one."""
    # Look for existing open conversation
    existing = frappe.get_all(
        "Chat Conversation",
        filters={
            "channel_account": channel_account,
            "contact": contact,
            "status": ["in", ["Open", "Assigned"]],
        },
        fields=["name"],
        limit=1,
    )

    if existing:
        return frappe.get_doc("Chat Conversation", existing[0].name)

    # Create new conversation
    conv = frappe.get_doc({
        "doctype": "Chat Conversation",
        "channel_account": channel_account,
        "contact": contact,
        "status": "Open",
        "platform_thread_id": platform_id,
    })
    conv.insert(ignore_permissions=True)
    return conv


@frappe.whitelist()
def sync_accounts_status():
    """Sync channel account statuses from the gateway.
    
    Called periodically by the scheduler (every 5 minutes).
    """
    tenants = frappe.get_all(
        "CRM Tenant",
        filters={"is_active": 1},
        fields=["name", "gateway_url", "gateway_tenant_id"],
    )

    for tenant in tenants:
        if not tenant.gateway_tenant_id:
            continue

        gateway_url = tenant.gateway_url or "http://localhost:8080"
        try:
            import requests
            resp = requests.get(
                f"{gateway_url}/api/bridge/adapters",
                timeout=5,
            )
            if resp.status_code != 200:
                continue

            data = resp.json()
            running_ids = {a["account_id"] for a in data.get("adapters", [])}

            # Update account statuses
            accounts = frappe.get_all(
                "Channel Account",
                filters={"tenant": tenant.name},
                fields=["name", "gateway_account_id", "status"],
            )

            for acc in accounts:
                if not acc.gateway_account_id:
                    continue
                is_running = acc.gateway_account_id in running_ids
                expected_status = "Active" if is_running else "Inactive"
                if acc.status != expected_status:
                    frappe.db.set_value("Channel Account", acc.name, "status", expected_status)

        except Exception as e:
            frappe.log_error(f"Failed to sync accounts for tenant {tenant.name}: {e}")

    frappe.db.commit()


@frappe.whitelist()
def get_gateway_health(tenant):
    """Check gateway health for a tenant."""
    doc = frappe.get_doc("CRM Tenant", tenant)
    gateway_url = doc.gateway_url or "http://localhost:8080"
    try:
        import requests
        resp = requests.get(f"{gateway_url}/api/health", timeout=5)
        return resp.json()
    except Exception as e:
        return {"status": "error", "message": str(e)}


@frappe.whitelist()
def get_conversation_messages(conversation, limit=50, offset=0):
    """Get messages for a conversation (used by the chat UI)."""
    messages = frappe.get_all(
        "Chat Message",
        filters={"conversation": conversation},
        fields=["name", "direction", "content_type", "content", "sender_type",
                "sender_name", "creation", "platform_message_id"],
        order_by="creation asc",
        limit_page_length=limit,
        start=offset,
    )
    return messages
