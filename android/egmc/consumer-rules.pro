# EGMC SDK consumer ProGuard / R8 规则（随 AAR 下发给宿主 App）

# SDK 公共 API 不混淆、不改名
-keep class com.elegantgeek.egmc.EgmcClient { public *; }
-keep class com.elegantgeek.egmc.EgmcClient$Builder { public *; }
-keep class com.elegantgeek.egmc.EgmcException { *; }
-keep class com.elegantgeek.egmc.EgmcServerInfo { *; }
-keep class com.elegantgeek.egmc.EgmcCapabilities { *; }
-keep class com.elegantgeek.egmc.EgmcTool { *; }
-keep class com.elegantgeek.egmc.EgmcToolResult { *; }
-keep class com.elegantgeek.egmc.EgmcResource { *; }
-keep class com.elegantgeek.egmc.EgmcResourceTemplate { *; }
-keep class com.elegantgeek.egmc.EgmcResourceContent { *; }
-keep class com.elegantgeek.egmc.EgmcPrompt { *; }
-keep class com.elegantgeek.egmc.EgmcPromptResult { *; }

# JNI 桥面对象：native 符号按类名 + 方法名绑定，禁止剥离/混淆
-keep class com.elegantgeek.egmc.EgmcNative { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}