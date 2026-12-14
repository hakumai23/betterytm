#include "auth_webview_plugin.h"

#include <gtk/gtk.h>
#include <webkit2/webkit2.h>
#include <string>

struct LoginSession {
  FlMethodCall* call;
  GtkWidget* window;
  GtkWidget* done_btn;
  WebKitWebView* webview;
  GCancellable* cancellable;
  int refcount;
  bool responded;
  bool capturing;
};

static void login_session_ref(LoginSession* sess) {
  sess->refcount++;
}

static void login_session_unref(LoginSession* sess) {
  sess->refcount--;
  if (sess->refcount <= 0) {
    if (sess->cancellable) {
      g_object_unref(sess->cancellable);
      sess->cancellable = nullptr;
    }
    if (sess->call) {
      g_object_unref(sess->call);
      sess->call = nullptr;
    }
    delete sess;
  }
}

static void respond_login_once(LoginSession* sess,
                               const char* success_val,
                               const char* err_code,
                               const char* err_msg) {
  if (sess->responded) return;
  sess->responded = true;
  if (err_code != nullptr) {
    fl_method_call_respond_error(sess->call, err_code,
                                 err_msg ? err_msg : "error", nullptr, nullptr);
  } else {
    g_autoptr(FlValue) result =
        fl_value_new_string(success_val ? success_val : "");
    fl_method_call_respond_success(sess->call, result, nullptr);
  }
}

static void on_cookies_ready(GObject* source_object,
                             GAsyncResult* res,
                             gpointer user_data) {
  LoginSession* sess = static_cast<LoginSession*>(user_data);
  WebKitCookieManager* mgr = WEBKIT_COOKIE_MANAGER(source_object);
  GError* err = nullptr;
  GList* cookies =
      webkit_cookie_manager_get_cookies_finish(mgr, res, &err);

  if (err != nullptr) {
    const bool cancelled =
        g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED);
    if (!cancelled) {
      respond_login_once(sess, nullptr, "COOKIE_ERR", err->message);
    }
    g_error_free(err);
  } else {
    std::string header;
    for (GList* l = cookies; l != nullptr; l = l->next) {
      SoupCookie* c = static_cast<SoupCookie*>(l->data);
      const char* name = soup_cookie_get_name(c);
      const char* val = soup_cookie_get_value(c);
      if (name && val) {
        if (!header.empty()) header += "; ";
        header += name;
        header += "=";
        header += val;
      }
    }
    respond_login_once(sess, header.c_str(), nullptr, nullptr);
  }

  if (cookies) {
    g_list_free_full(cookies,
                     reinterpret_cast<GDestroyNotify>(soup_cookie_free));
  }
  if (sess->window) {
    gtk_widget_destroy(sess->window);
  }
  login_session_unref(sess);
}

static void on_done_clicked(GtkButton* /*button*/, gpointer user_data) {
  LoginSession* sess = static_cast<LoginSession*>(user_data);
  if (sess->responded || sess->capturing || !sess->webview) return;
  sess->capturing = true;
  if (sess->done_btn) {
    gtk_widget_set_sensitive(sess->done_btn, FALSE);
  }
  login_session_ref(sess);
  WebKitWebContext* ctx = webkit_web_view_get_context(sess->webview);
  WebKitCookieManager* mgr = webkit_web_context_get_cookie_manager(ctx);
  webkit_cookie_manager_get_cookies(
      mgr, "https://music.youtube.com/", sess->cancellable, on_cookies_ready,
      sess);
}

static gboolean on_window_delete(GtkWidget* /*widget*/,
                                 GdkEvent* /*event*/,
                                 gpointer user_data) {
  LoginSession* sess = static_cast<LoginSession*>(user_data);
  if (sess->cancellable) {
    g_cancellable_cancel(sess->cancellable);
  }
  respond_login_once(sess, "", nullptr, nullptr);
  return FALSE;
}

static void on_window_destroy(GtkWidget* /*widget*/, gpointer user_data) {
  LoginSession* sess = static_cast<LoginSession*>(user_data);
  sess->window = nullptr;
  sess->done_btn = nullptr;
  sess->webview = nullptr;
  if (sess->cancellable) {
    g_cancellable_cancel(sess->cancellable);
  }
  respond_login_once(sess, "", nullptr, nullptr);
  login_session_unref(sess);
}

static void handle_open_google_login(FlMethodCall* call) {
  LoginSession* sess = new LoginSession();
  sess->call = FL_METHOD_CALL(g_object_ref(call));
  sess->window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
  sess->cancellable = g_cancellable_new();
  sess->refcount = 1;
  sess->responded = false;
  sess->capturing = false;

  gtk_window_set_title(GTK_WINDOW(sess->window),
                       "BetterYTM - Sign in to YouTube Music");
  gtk_window_set_default_size(GTK_WINDOW(sess->window), 920, 720);

  GtkWidget* vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  GtkWidget* hbar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
  gtk_container_set_border_width(GTK_CONTAINER(hbar), 8);

  GtkWidget* label = gtk_label_new(
      "Sign in to your Google / YouTube Music account, then click Done.");
  sess->done_btn = gtk_button_new_with_label("Done (Capture Session)");
  gtk_box_pack_start(GTK_BOX(hbar), label, TRUE, TRUE, 4);
  gtk_box_pack_end(GTK_BOX(hbar), sess->done_btn, FALSE, FALSE, 4);

  sess->webview = WEBKIT_WEB_VIEW(webkit_web_view_new());
  webkit_web_view_load_uri(
      sess->webview,
      "https://accounts.google.com/ServiceLogin?service=youtube&continue=https://music.youtube.com/");

  gtk_box_pack_start(GTK_BOX(vbox), hbar, FALSE, FALSE, 0);
  gtk_box_pack_start(GTK_BOX(vbox), GTK_WIDGET(sess->webview), TRUE, TRUE, 0);
  gtk_container_add(GTK_CONTAINER(sess->window), vbox);

  g_signal_connect(sess->done_btn, "clicked", G_CALLBACK(on_done_clicked),
                   sess);
  g_signal_connect(sess->window, "delete-event", G_CALLBACK(on_window_delete),
                   sess);
  g_signal_connect(sess->window, "destroy", G_CALLBACK(on_window_destroy),
                   sess);

  gtk_widget_show_all(sess->window);
}

struct JsEvalSession {
  FlMethodCall* call;
  GtkWidget* hidden_window;
  WebKitWebView* webview;
  GCancellable* cancellable;
  std::string script;
  int refcount;
  bool responded;
  bool eval_started;
};

static void js_session_ref(JsEvalSession* s) {
  s->refcount++;
}

static void js_session_unref(JsEvalSession* s) {
  s->refcount--;
  if (s->refcount <= 0) {
    if (s->cancellable) {
      g_object_unref(s->cancellable);
      s->cancellable = nullptr;
    }
    if (s->call) {
      g_object_unref(s->call);
      s->call = nullptr;
    }
    delete s;
  }
}

static void on_js_eval_finished(GObject* source_object,
                                GAsyncResult* res,
                                gpointer user_data) {
  JsEvalSession* js_sess = static_cast<JsEvalSession*>(user_data);
  GError* err = nullptr;
  JSCValue* value = webkit_web_view_evaluate_javascript_finish(
      WEBKIT_WEB_VIEW(source_object), res, &err);
  if (!js_sess->responded) {
    js_sess->responded = true;
    if (err != nullptr) {
      fl_method_call_respond_error(js_sess->call, "JS_ERR", err->message,
                                   nullptr, nullptr);
    } else {
      gchar* str = value ? jsc_value_to_string(value) : g_strdup("");
      g_autoptr(FlValue) result = fl_value_new_string(str ? str : "");
      fl_method_call_respond_success(js_sess->call, result, nullptr);
      g_free(str);
    }
  }
  if (err) g_error_free(err);
  if (value) g_object_unref(value);
  if (js_sess->hidden_window) {
    gtk_widget_destroy(js_sess->hidden_window);
  }
  js_session_unref(js_sess);
}

static void on_js_load_changed(WebKitWebView* webview,
                               WebKitLoadEvent load_event,
                               gpointer user_data) {
  JsEvalSession* js_sess = static_cast<JsEvalSession*>(user_data);
  if (load_event != WEBKIT_LOAD_FINISHED || js_sess->eval_started) return;
  js_sess->eval_started = true;
  js_session_ref(js_sess);
  webkit_web_view_evaluate_javascript(
      webview, js_sess->script.c_str(), -1, nullptr, nullptr,
      js_sess->cancellable, on_js_eval_finished, js_sess);
}

static void on_js_window_destroy(GtkWidget* /*widget*/, gpointer user_data) {
  JsEvalSession* js_sess = static_cast<JsEvalSession*>(user_data);
  js_sess->hidden_window = nullptr;
  js_sess->webview = nullptr;
  if (js_sess->cancellable) {
    g_cancellable_cancel(js_sess->cancellable);
  }
  if (!js_sess->responded) {
    js_sess->responded = true;
    g_autoptr(FlValue) result = fl_value_new_string("");
    fl_method_call_respond_success(js_sess->call, result, nullptr);
  }
  js_session_unref(js_sess);
}

static void handle_eval_js(FlMethodCall* call, FlValue* args) {
  const char* script = "";
  if (args && fl_value_get_type(args) == FL_VALUE_TYPE_MAP) {
    FlValue* val = fl_value_lookup_string(args, "script");
    if (val && fl_value_get_type(val) == FL_VALUE_TYPE_STRING) {
      script = fl_value_get_string(val);
    }
  }
  JsEvalSession* js_sess = new JsEvalSession();
  js_sess->call = FL_METHOD_CALL(g_object_ref(call));
  js_sess->hidden_window = gtk_offscreen_window_new();
  js_sess->webview = WEBKIT_WEB_VIEW(webkit_web_view_new());
  js_sess->cancellable = g_cancellable_new();
  js_sess->script = script ? script : "";
  js_sess->refcount = 1;
  js_sess->responded = false;
  js_sess->eval_started = false;

  gtk_container_add(GTK_CONTAINER(js_sess->hidden_window),
                    GTK_WIDGET(js_sess->webview));
  g_signal_connect(js_sess->webview, "load-changed",
                   G_CALLBACK(on_js_load_changed), js_sess);
  g_signal_connect(js_sess->hidden_window, "destroy",
                   G_CALLBACK(on_js_window_destroy), js_sess);
  gtk_widget_show_all(js_sess->hidden_window);
  webkit_web_view_load_uri(js_sess->webview, "https://music.youtube.com/");
}

static void method_call_cb(FlMethodChannel* /*channel*/,
                           FlMethodCall* method_call,
                           gpointer /*user_data*/) {
  const gchar* method = fl_method_call_get_name(method_call);
  FlValue* args = fl_method_call_get_args(method_call);
  if (g_strcmp0(method, "openGoogleLogin") == 0) {
    handle_open_google_login(method_call);
  } else if (g_strcmp0(method, "evalPoTokenJs") == 0) {
    handle_eval_js(method_call, args);
  } else {
    fl_method_call_respond_not_implemented(method_call, nullptr);
  }
}

void auth_webview_plugin_register_with_registrar(FlPluginRegistrar* registrar) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  FlMethodChannel* channel = fl_method_channel_new(
      fl_plugin_registrar_get_messenger(registrar),
      "com.betterytm/auth_webview",
      FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel, method_call_cb, nullptr,
                                            nullptr);
  g_object_set_data_full(G_OBJECT(registrar), "betterytm_auth_channel",
                         channel, g_object_unref);
}
