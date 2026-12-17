#!/usr/bin/env bash
# Exercise the upstream codec on a public, fixed test vector.
set -euo pipefail
src=$(cd "${1:?MeshCore source checkout}/src" && pwd)
cd "$(dirname "$0")"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
echo 'struct Stream {void print(char){}};' >"$dir/Stream.h"
cat >"$dir/AES.h" <<'CPP'
#include <openssl/aes.h>
struct AES128 {
    AES_KEY enc,dec;
    void setKey(const uint8_t *p,size_t) {
        AES_set_encrypt_key(p,128,&enc);
        AES_set_decrypt_key(p,128,&dec);
    }
    void encryptBlock(uint8_t *o,const uint8_t *i){ AES_encrypt(i,o,&enc); }
    void decryptBlock(uint8_t *o,const uint8_t *i){ AES_decrypt(i,o,&dec); }
};
CPP
cat >"$dir/SHA256.h" <<'CPP'
#include <openssl/hmac.h>
#include <openssl/sha.h>
#define SHA256 TestHash
struct TestHash {
    SHA256_CTX ctx;
    HMAC_CTX* h=nullptr;
    TestHash(){ SHA256_Init(&ctx); }
    ~TestHash(){ HMAC_CTX_free(h); }
    void resetHMAC(const uint8_t *p,int n){
        h=HMAC_CTX_new();
        HMAC_Init_ex(h,p,n,EVP_sha256(),nullptr);
    }
    void update(const uint8_t *p,size_t n){
        if(h) HMAC_Update(h,p,n);
        else SHA256_Update(&ctx,p,n);
    }
    void finalize(uint8_t *p,size_t n){
        uint8_t data[32];
        SHA256_Final(data,&ctx);
        memcpy(p,data,n);
    }
    void finalizeHMAC(const uint8_t*,int,uint8_t *p,int n){
        uint8_t data[32];
        unsigned len;
        HMAC_Final(h,data,&len);
        memcpy(p,data,n);
    }
};
CPP
cat >"$dir/main.cpp" <<'CPP'
#include "Utils.h"
#include <cstdio>
#include <cstdlib>
#include <cassert>
int main(int argc,char** argv){
    if(argc==4){
        uint8_t key[32]={}, data[69]={}, plain[64]={}, hash;
        for(int i=0;i<16;i++) assert(sscanf(argv[1]+2*i,"%2hhx",key+i)==1);
        for(int i=0;i<69;i++) assert(sscanf(argv[2]+2*i,"%2hhx",data+i)==1);
        mesh::Utils::sha256(&hash,1,key,16);
        assert(data[0]==0x1a && data[1]==0 && data[2]==hash);
        assert(mesh::Utils::MACThenDecrypt(key,plain,data+3,66)==64);
        assert(plain[0]==255 && plain[1]==255 && plain[2]==61 && plain[3]==atoi(argv[3]));
        return 0;
    }
    uint8_t secret[32]={},frame[96]={0x15,0},plain[96]={0xd2,4},back[96]={};
    for(int i=0;i<16;++i) secret[i]=i;
    mesh::Utils::sha256(frame+2,1,secret,16);
    memcpy(plain+5,"Alice: Checking in",18);
    int n=mesh::Utils::encryptThenMAC(secret,frame+3,plain,23);
    assert(mesh::Utils::MACThenDecrypt(secret,back,frame+3,n)==32);
    assert(!memcmp(plain,back,32));
    for(int i=0;i<n+3;++i) printf("%02x",frame[i]);
}
CPP
c++ -std=c++17 -Wno-deprecated-declarations -I"$dir" -I"$src" "$src/Utils.cpp" "$dir/main.cpp" -lcrypto -o "$dir/test"
stock=$("$dir/test")
host=$(python3 -c 'import roof;print(roof.seal(bytes(range(16)),"Alice","Checking in",1234).hex())')
test "$host" = "$stock"
echo "Stock group text vector matched"
read -r key frame < <(python3 -c 'from tdma import Codec,Record,HELLO
c=Codec(bytes(range(32)),bytes(range(16)))
print(c.aes.hex(),c.pack(Record(HELLO,1,2,1,0,1,0,0,0,123,0)).hex())')
"$dir/test" "$key" "$frame" 49
echo "Stock codec decrypted coordination datagram"
for kind in 81 82 83; do
    read -r key frame < <(python3 -c 'from recovery import Recovery
from tdma import Codec
import random,sys
c=Codec(bytes(range(32)),bytes(range(16)))
r=Recovery(c,dict(id=1,seq=0,high={}),0,random.Random(1))
print(c.aes.hex(),r.pack(int(sys.argv[1]),bytes(32)).hex())' "$kind")
    "$dir/test" "$key" "$frame" "$kind"
done
echo "Stock codec decrypted all three recovery datagrams"
