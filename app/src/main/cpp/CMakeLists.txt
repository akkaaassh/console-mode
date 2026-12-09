cmake_minimum_required(VERSION 3.22.1)
project(airplaytv C CXX)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

set(TP ${CMAKE_CURRENT_SOURCE_DIR}/third_party)
set(UX ${TP}/uxplay/lib)

# ---- OpenSSL (libcrypto) ----------------------------------------------------
# On Android it comes from Google's prefab package (see app/build.gradle.kts).
# For a host compile check, pass -DHOST_CHECK=ON to use the system OpenSSL.
if(HOST_CHECK)
    find_package(OpenSSL REQUIRED)
    set(CRYPTO_LIB OpenSSL::Crypto)
else()
    find_package(openssl REQUIRED CONFIG)
    set(CRYPTO_LIB openssl::crypto)
endif()

set(COMMON_DEFS
    STANDALONE TARGET_POSIX _LINUX _REENTRANT NOHOLD
    __STDC_CONSTANT_MACROS __STDC_LIMIT_MACROS
    OPENSSL_API_COMPAT=0x10101000L)

# ---- libplist ---------------------------------------------------------------
file(GLOB PLIST_SRC ${TP}/libplist/src/*.c ${TP}/libplist/libcnary/*.c)
add_library(plist STATIC ${PLIST_SRC})
target_include_directories(plist
    PUBLIC  ${TP}/libplist/include
    PRIVATE ${TP}/libplist/src ${TP}/libplist/libcnary/include)
target_compile_definitions(plist PRIVATE
    PACKAGE_VERSION="2.7.0" PACKAGE_STRING="libplist 2.7.0"
    HAVE_STRNDUP HAVE_STRPTIME HAVE_TM_TM_GMTOFF HAVE_TM_TM_ZONE
    HAVE_LOCALTIME_R HAVE_GMTIME_R)
target_compile_options(plist PRIVATE -w)

# ---- UxPlay AirPlay core ----------------------------------------------------
file(GLOB UX_SRC
    ${UX}/*.c
    ${UX}/playfair/*.c
    ${UX}/fairplay_v2/*.c
    ${UX}/llhttp/*.c)
add_library(airplay STATIC ${UX_SRC} ${CMAKE_CURRENT_SOURCE_DIR}/dnssd_android.c)
target_include_directories(airplay PUBLIC
    ${UX} ${UX}/playfair ${UX}/fairplay_v2 ${UX}/llhttp)
target_compile_definitions(airplay PUBLIC ${COMMON_DEFS} PLIST_210 PLIST_230)
target_compile_options(airplay PRIVATE -w -O2)
target_link_libraries(airplay PUBLIC plist ${CRYPTO_LIB})

# ---- Apple ALAC decoder (Apache 2.0) ----------------------------------------
set(ALAC ${TP}/alac)
add_library(alac STATIC
    ${ALAC}/ALACBitUtilities.c ${ALAC}/ALACDecoder.cpp ${ALAC}/EndianPortable.c
    ${ALAC}/ag_dec.c ${ALAC}/dp_dec.c ${ALAC}/matrix_dec.c)
target_include_directories(alac PUBLIC ${ALAC})
target_compile_options(alac PRIVATE -w)

# ---- JNI library ------------------------------------------------------------
add_library(airplaytv SHARED airplay_jni.cpp)
target_link_libraries(airplaytv airplay alac)
if(ANDROID)
    target_link_libraries(airplaytv log)
    # 16 KB page size support (required for new Play Store apps on Android 15+)
    target_link_options(airplaytv PRIVATE "-Wl,-z,max-page-size=16384")
else()
    find_package(JNI REQUIRED)
    target_include_directories(airplaytv PRIVATE ${JNI_INCLUDE_DIRS})
    target_link_libraries(airplaytv pthread)
endif()
