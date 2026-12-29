plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "com.elegantgeek.egmc"
    compileSdk = 35

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
        // 本期仅出 arm64-v8a；收敛 ABI，避免其他架构设备安装后 UnsatisfiedLinkError。
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
        }
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
        unitTests.all {
            // host 编译的 cdylib（EGMC/target/debug/libegmc_jni.so）供 JVM 冒烟加载
            it.systemProperty("java.library.path", "${rootProject.projectDir}/../target/debug")
            it.jvmArgs("--add-modules", "jdk.httpserver")
        }
    }
}

dependencies {
    api("org.jetbrains.kotlin:kotlin-stdlib:2.4.20")
    // 本地 JVM 单测（:egmc:testDebugUnitTest）用真实 org.json；Android 运行时由系统框架提供 org.json
    testImplementation("org.json:json:20180813")
    testImplementation("junit:junit:4.13.2")
}

val aarReleasePath = layout.buildDirectory.file("outputs/aar/egmc-release.aar")

publishing {
    publications {
        create<MavenPublication>("release") {
            groupId = "com.elegantgeek.egmc"
            artifactId = "egmc"
            version = "0.1.0"
            artifact(aarReleasePath) {
                extension = "aar"
            }
            pom {
                name.set("EGMC Android SDK")
                description.set("Kotlin facade AAR for the EGMC (Elegant Geek MCP Client) SDK")
                licenses {
                    license {
                        name.set("Apache-2.0")
                        url.set("https://www.apache.org/licenses/LICENSE-2.0.txt")
                    }
                }
                withXml {
                    val deps = asNode().appendNode("dependencies")
                    listOf("kotlin-stdlib").forEach { artifact ->
                        val d = deps.appendNode("dependency")
                        d.appendNode("groupId", "org.jetbrains.kotlin")
                        d.appendNode("artifactId", artifact)
                        d.appendNode("version", "2.4.20")
                        d.appendNode("scope", "api")
                    }
                }
            }
        }
    }
    repositories {
        maven { url = uri("${project.rootProject.projectDir}/maven") }
    }
}

// 发布前先产出 release AAR
tasks.matching { it.name.startsWith("publish") }.configureEach {
    dependsOn(tasks.named("assembleRelease"))
}