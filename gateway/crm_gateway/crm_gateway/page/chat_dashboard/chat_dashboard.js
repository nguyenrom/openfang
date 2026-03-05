frappe.pages["chat-dashboard"].on_page_load = function (wrapper) {
  const page = frappe.ui.make_app_page({
    parent: wrapper,
    title: "Chat Dashboard",
    single_column: false,
  });

  page.main.html(`
    <div class="chat-dashboard">
      <!-- Conversation sidebar -->
      <div class="chat-sidebar">
        <div class="chat-sidebar-header">
          <div class="chat-search">
            <input type="text" class="form-control chat-search-input"
                   placeholder="Search conversations..." />
          </div>
          <div class="chat-filters">
            <select class="form-control chat-status-filter">
              <option value="">All</option>
              <option value="Open" selected>Open</option>
              <option value="Assigned">Assigned</option>
              <option value="Resolved">Resolved</option>
              <option value="Closed">Closed</option>
            </select>
          </div>
        </div>
        <div class="conversation-list"></div>
      </div>

      <!-- Message area -->
      <div class="chat-main">
        <div class="chat-main-empty">
          <div class="empty-state">
            <i class="fa fa-comments-o"></i>
            <p>Select a conversation to start chatting</p>
          </div>
        </div>
        <div class="chat-main-active" style="display:none;">
          <div class="chat-header">
            <div class="chat-header-info">
              <h4 class="contact-name"></h4>
              <span class="channel-badge"></span>
              <span class="conversation-status-badge"></span>
            </div>
            <div class="chat-header-actions">
              <button class="btn btn-xs btn-default btn-assign">
                <i class="fa fa-user-plus"></i> Assign
              </button>
              <button class="btn btn-xs btn-success btn-resolve">
                <i class="fa fa-check"></i> Resolve
              </button>
            </div>
          </div>
          <div class="message-thread"></div>
          <div class="chat-input-area">
            <textarea class="form-control chat-input"
                      placeholder="Type a message..." rows="2"></textarea>
            <button class="btn btn-primary btn-send">
              <i class="fa fa-paper-plane"></i> Send
            </button>
          </div>
        </div>
      </div>
    </div>
  `);

  new ChatDashboard(page);
};

class ChatDashboard {
  constructor(page) {
    this.page = page;
    this.$wrapper = $(page.main);
    this.currentConversation = null;
    this.conversations = [];

    this.bindEvents();
    this.loadConversations();
    this.startRealtime();
  }

  bindEvents() {
    // Search
    this.$wrapper
      .find(".chat-search-input")
      .on("input", frappe.utils.debounce(() => this.loadConversations(), 300));

    // Status filter
    this.$wrapper.find(".chat-status-filter").on("change", () => this.loadConversations());

    // Send message
    this.$wrapper.find(".btn-send").on("click", () => this.sendMessage());
    this.$wrapper.find(".chat-input").on("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        this.sendMessage();
      }
    });

    // Assign
    this.$wrapper.find(".btn-assign").on("click", () => this.assignConversation());

    // Resolve
    this.$wrapper.find(".btn-resolve").on("click", () => this.resolveConversation());
  }

  loadConversations() {
    const status = this.$wrapper.find(".chat-status-filter").val();
    const search = this.$wrapper.find(".chat-search-input").val();

    const filters = {};
    if (status) filters.status = status;

    frappe.call({
      method: "frappe.client.get_list",
      args: {
        doctype: "Chat Conversation",
        filters: filters,
        fields: [
          "name", "title", "status", "contact", "channel_account",
          "assigned_agent", "last_message_at", "last_message_preview",
          "message_count",
        ],
        order_by: "last_message_at desc",
        limit_page_length: 50,
      },
      callback: (r) => {
        this.conversations = r.message || [];
        this.renderConversationList();
      },
    });
  }

  renderConversationList() {
    const $list = this.$wrapper.find(".conversation-list");
    $list.empty();

    if (!this.conversations.length) {
      $list.html(`
        <div class="empty-conversations">
          <p class="text-muted">No conversations found</p>
        </div>
      `);
      return;
    }

    this.conversations.forEach((conv) => {
      const isActive = this.currentConversation?.name === conv.name;
      const statusClass = {
        Open: "indicator-blue",
        Assigned: "indicator-orange",
        Resolved: "indicator-green",
        Closed: "indicator-gray",
      }[conv.status] || "indicator-gray";

      const timeAgo = conv.last_message_at
        ? frappe.datetime.comment_when(conv.last_message_at)
        : "";

      const $item = $(`
        <div class="conversation-item ${isActive ? "active" : ""}"
             data-name="${conv.name}">
          <div class="conv-top">
            <span class="conv-title">${frappe.utils.escape_html(conv.title || conv.name)}</span>
            <span class="conv-time">${timeAgo}</span>
          </div>
          <div class="conv-bottom">
            <span class="conv-preview">${frappe.utils.escape_html(conv.last_message_preview || "")}</span>
            <span class="indicator ${statusClass} conv-status">${conv.status}</span>
          </div>
          ${conv.message_count ? `<span class="conv-count">${conv.message_count}</span>` : ""}
        </div>
      `);

      $item.on("click", () => this.selectConversation(conv));
      $list.append($item);
    });
  }

  selectConversation(conv) {
    this.currentConversation = conv;
    this.renderConversationList();
    this.$wrapper.find(".chat-main-empty").hide();
    this.$wrapper.find(".chat-main-active").show();

    // Update header
    this.$wrapper.find(".contact-name").text(conv.title || conv.name);

    // Fetch channel info
    if (conv.channel_account) {
      frappe.call({
        method: "frappe.client.get",
        args: { doctype: "Channel Account", name: conv.channel_account },
        callback: (r) => {
          if (r.message) {
            const channelIcons = {
              messenger: "💬",
              instagram: "📸",
              zalo: "💙",
              whatsapp: "📱",
              viber: "💜",
            };
            const icon = channelIcons[r.message.channel_type] || "📨";
            this.$wrapper
              .find(".channel-badge")
              .html(`<span class="badge badge-info">${icon} ${r.message.channel_type}</span>`);
          }
        },
      });
    }

    const statusColors = {
      Open: "blue", Assigned: "orange", Resolved: "green", Closed: "gray",
    };
    this.$wrapper
      .find(".conversation-status-badge")
      .html(`<span class="indicator-pill ${statusColors[conv.status] || "gray"}">${conv.status}</span>`);

    this.loadMessages();
  }

  loadMessages() {
    if (!this.currentConversation) return;

    frappe.call({
      method: "crm_gateway.crm_gateway.api.gateway.get_conversation_messages",
      args: { conversation: this.currentConversation.name, limit: 100 },
      callback: (r) => {
        this.renderMessages(r.message || []);
      },
    });
  }

  renderMessages(messages) {
    const $thread = this.$wrapper.find(".message-thread");
    $thread.empty();

    messages.forEach((msg) => {
      const isInbound = msg.direction === "Inbound";
      const alignment = isInbound ? "msg-inbound" : "msg-outbound";
      const senderLabel = isInbound
        ? msg.sender_name || "Customer"
        : msg.sender_name || "Agent";
      const time = frappe.datetime.str_to_user(msg.creation);

      $thread.append(`
        <div class="message-bubble ${alignment}">
          <div class="msg-sender">${frappe.utils.escape_html(senderLabel)}</div>
          <div class="msg-content">${frappe.utils.escape_html(msg.content)}</div>
          <div class="msg-time">${time}</div>
        </div>
      `);
    });

    // Scroll to bottom
    $thread.scrollTop($thread[0].scrollHeight);
  }

  sendMessage() {
    if (!this.currentConversation) return;
    const $input = this.$wrapper.find(".chat-input");
    const text = $input.val().trim();
    if (!text) return;

    $input.val("");
    const $btn = this.$wrapper.find(".btn-send");
    $btn.prop("disabled", true);

    frappe.call({
      method: "frappe.client.get",
      args: { doctype: "Chat Conversation", name: this.currentConversation.name },
      callback: (r) => {
        if (r.message) {
          frappe.xcall(
            "frappe.client.run_doc_method",
            {
              dt: "Chat Conversation",
              dn: this.currentConversation.name,
              method: "reply",
              args: { text: text },
            }
          ).then(() => {
            this.loadMessages();
            this.loadConversations();
          }).catch((err) => {
            frappe.msgprint({ message: "Failed to send: " + err, indicator: "red" });
          }).finally(() => {
            $btn.prop("disabled", false);
          });
        }
      },
    });
  }

  assignConversation() {
    if (!this.currentConversation) return;

    const dialog = new frappe.ui.Dialog({
      title: "Assign Conversation",
      fields: [
        {
          fieldname: "agent",
          fieldtype: "Link",
          options: "User",
          label: "Agent",
          reqd: 1,
        },
      ],
      primary_action_label: "Assign",
      primary_action: (values) => {
        frappe.xcall("frappe.client.run_doc_method", {
          dt: "Chat Conversation",
          dn: this.currentConversation.name,
          method: "assign_to",
          args: { agent: values.agent },
        }).then(() => {
          dialog.hide();
          this.loadConversations();
        });
      },
    });
    dialog.show();
  }

  resolveConversation() {
    if (!this.currentConversation) return;

    frappe.confirm("Resolve this conversation?", () => {
      frappe.xcall("frappe.client.run_doc_method", {
        dt: "Chat Conversation",
        dn: this.currentConversation.name,
        method: "resolve",
      }).then(() => {
        this.loadConversations();
        this.$wrapper
          .find(".conversation-status-badge")
          .html('<span class="indicator-pill green">Resolved</span>');
      });
    });
  }

  startRealtime() {
    frappe.realtime.on("new_message", (data) => {
      // Refresh conversation list
      this.loadConversations();

      // If viewing the affected conversation, reload messages
      if (
        this.currentConversation &&
        this.currentConversation.name === data.conversation
      ) {
        this.loadMessages();
      }

      // Desktop notification
      if (Notification.permission === "granted") {
        new Notification(`New message from ${data.contact}`, {
          body: data.content,
          icon: "/assets/crm_gateway/images/chat-icon.png",
        });
      }
    });

    // Request notification permission
    if (Notification.permission === "default") {
      Notification.requestPermission();
    }
  }
}
