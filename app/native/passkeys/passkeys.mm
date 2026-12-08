// Native passkeys for the Browser page: Apple's browser APIs of AuthenticationServices, for the passkeys of
// the system (iCloud Keychain, the apps of other providers, a phone by QR code) and for security keys, with
// the real origin of the page that asks.
//
// The module is a thin layer. It takes one request as JSON that `app/src/passkey-request.ts` has already
// checked and normalized, makes the requests of Apple's API from it, shows nothing itself (the system's sheet
// does), and gives the answer back as JSON that the same file turns into what WebAuthn returns to a page. The
// file knows nothing of web pages, origins that are allowed, or DOMException names: every error leaves with
// the code and domain of the NSError that Apple's API gave, never with a sentence in the language of the
// system.
//
// The API needs the entitlement `com.apple.developer.web-browser.public-key-credential` in the signature of
// the app, which Apple grants to a team on request. Without it nothing here is used: `status()` says so and
// `perform()` refuses before it touches the API. All of it runs on the main thread of the process, which is
// the thread of Electron's main process too. docs/passkeys-on-macos.md says what is proven and what is not.
//
// Written from Apple's headers (AuthenticationServices.framework). The shape of it (JSON in, JSON out,
// platform and security key requests in one controller, the authorization of the browser first) follows
// ideas of two MIT projects, 0-AI-UG/cate and iamEvanYT/electron-webauthn; no code of theirs is in this file.

#define NAPI_VERSION 8
#import <AppKit/AppKit.h>
#import <AuthenticationServices/AuthenticationServices.h>
#import <Foundation/Foundation.h>
#import <Security/Security.h>
#include <node_api.h>
#include <string>

static NSString *const kEntitlement = @"com.apple.developer.web-browser.public-key-credential";
static NSString *const kAuthorizationDomain = @"com.apple.AuthenticationServices.AuthorizationError";

#pragma mark - Small helpers

static NSString *stringOf(id value) { return [value isKindOfClass:[NSString class]] ? value : nil; }
static NSArray *arrayOf(id value) { return [value isKindOfClass:[NSArray class]] ? value : nil; }
static NSDictionary *dictionaryOf(id value) { return [value isKindOfClass:[NSDictionary class]] ? value : nil; }

static NSData *decodeBase64Url(NSString *text) {
  if (text == nil) return nil;
  NSString *base = [[text stringByReplacingOccurrencesOfString:@"-" withString:@"+"]
      stringByReplacingOccurrencesOfString:@"_" withString:@"/"];
  while (base.length % 4 != 0) base = [base stringByAppendingString:@"="];
  return [[NSData alloc] initWithBase64EncodedString:base options:0];
}

static NSString *encodeBase64Url(NSData *data) {
  if (data == nil) return @"";
  NSString *base = [data base64EncodedStringWithOptions:0];
  base = [base stringByReplacingOccurrencesOfString:@"+" withString:@"-"];
  base = [base stringByReplacingOccurrencesOfString:@"/" withString:@"_"];
  return [base stringByReplacingOccurrencesOfString:@"=" withString:@""];
}

static NSString *jsonOf(NSDictionary *object) {
  NSData *data = [NSJSONSerialization dataWithJSONObject:object options:0 error:nil];
  if (data == nil) return @"{\"ok\":false,\"error\":\"internal\"}";
  return [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
}

static NSString *textArgument(napi_env env, napi_value value) {
  size_t length = 0;
  if (napi_get_value_string_utf8(env, value, nullptr, 0, &length) != napi_ok || length > 1048576) return nil;
  std::string buffer(length + 1, '\0');
  if (napi_get_value_string_utf8(env, value, buffer.data(), buffer.size(), &length) != napi_ok) return nil;
  return [[NSString alloc] initWithBytes:buffer.data() length:length encoding:NSUTF8StringEncoding];
}

#pragma mark - What this process may do

/// Whether the signature of this process carries the browser entitlement. Reading it asks the system, not the file.
static bool hasEntitlement() {
  SecTaskRef task = SecTaskCreateFromSelf(kCFAllocatorDefault);
  if (task == nullptr) return false;
  CFTypeRef value = SecTaskCopyValueForEntitlement(task, (__bridge CFStringRef)kEntitlement, nullptr);
  bool on = value != nullptr && CFGetTypeID(value) == CFBooleanGetTypeID() && CFBooleanGetValue((CFBooleanRef)value);
  if (value != nullptr) CFRelease(value);
  CFRelease(task);
  return on;
}

static bool platformApiExists() {
  if (@available(macOS 13.5, *)) return true;
  return false;
}

static bool securityKeyApiExists() {
  if (@available(macOS 14.4, *)) return true;
  return false;
}

static NSString *authorizationName(ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationState state)
    API_AVAILABLE(macos(13.3)) {
  switch (state) {
    case ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateAuthorized: return @"authorized";
    case ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateDenied: return @"denied";
    case ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateNotDetermined: return @"notDetermined";
  }
  return @"unavailable";
}

/// What the person has said to the system's question whether this app may use passkeys, or "unavailable" when
/// the question cannot be asked: the API is missing or the entitlement is. The manager is not touched then.
static NSString *currentAuthorization() {
  if (!platformApiExists() || !hasEntitlement()) return @"unavailable";
  if (@available(macOS 13.3, *)) {
    ASAuthorizationWebBrowserPublicKeyCredentialManager *manager = [[ASAuthorizationWebBrowserPublicKeyCredentialManager alloc] init];
    return authorizationName(manager.authorizationStateForPlatformCredentials);
  }
  return @"unavailable";
}

#pragma mark - Giving an answer to JavaScript

// An answer is always given later, from the main queue, whatever it is: the caller can rely on one order. It
// goes through a thread-safe function, so that Node runs the callback inside its own callback scope and the
// promises of the caller continue at once, instead of waiting for the next thing Node does.

static void callJavaScript(napi_env env, napi_value callback, void *, void *data) {
  std::string *text = static_cast<std::string *>(data);
  if (env != nullptr && callback != nullptr) {
    napi_value argument;
    napi_value undefined;
    if (napi_create_string_utf8(env, text->c_str(), text->size(), &argument) == napi_ok &&
        napi_get_undefined(env, &undefined) == napi_ok) {
      napi_call_function(env, undefined, callback, 1, &argument, nullptr);
    }
  }
  delete text;
}

/// Set when the Node environment goes away: from then on no thread-safe function is called, and no request
/// is started, whatever the system still has queued or waiting for the person.
static bool gTornDown = false;

/// A callback of JavaScript that can be called once, from the main queue.
@interface PasskeyReply : NSObject
@property(nonatomic) napi_threadsafe_function function;
@property(nonatomic) BOOL used;
- (void)send:(NSString *)text;
@end

@implementation PasskeyReply
- (void)send:(NSString *)text {
  if (self.used || self.function == nullptr || gTornDown) return;
  self.used = YES;
  napi_threadsafe_function function = self.function;
  self.function = nullptr;
  const char *utf8 = text.UTF8String ?: "";
  napi_call_threadsafe_function(function, new std::string(utf8), napi_tsfn_nonblocking);
  napi_release_threadsafe_function(function, napi_tsfn_release);
}
@end

static PasskeyReply *replyFrom(napi_env env, napi_value callback, const char *name) {
  napi_valuetype type;
  if (napi_typeof(env, callback, &type) != napi_ok || type != napi_function) return nil;
  napi_value resource;
  if (napi_create_string_utf8(env, name, NAPI_AUTO_LENGTH, &resource) != napi_ok) return nil;
  napi_threadsafe_function function;
  if (napi_create_threadsafe_function(env, callback, nullptr, resource, 0, 1, nullptr, nullptr, nullptr,
                                      callJavaScript, &function) != napi_ok) {
    return nil;
  }
  // A question that waits for the person must not keep the process alive.
  napi_unref_threadsafe_function(env, function);
  PasskeyReply *reply = [PasskeyReply new];
  reply.function = function;
  return reply;
}

/// Sends the answer from the main queue, after the call that asked has returned.
static void sendLater(PasskeyReply *reply, NSString *text) {
  dispatch_async(dispatch_get_main_queue(), ^{ [reply send:text]; });
}

static NSDictionary *failure(NSString *reason, NSError *error = nil) {
  NSMutableDictionary *answer = [@{ @"ok" : @NO, @"reason" : reason } mutableCopy];
  if (error != nil) {
    answer[@"code"] = @(error.code);
    answer[@"domain"] = error.domain ?: @"";
  }
  return answer;
}

#pragma mark - One ceremony

/// The request that is on the screen now. The system shows one sheet at a time, so there is one.
@class PasskeyCeremony;
static PasskeyCeremony *activeCeremony = nil;

@interface PasskeyCeremony : NSObject <ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding>
@property(nonatomic, copy) NSString *identifier;
@property(nonatomic) BOOL creating;
@property(nonatomic, strong) PasskeyReply *reply;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) ASAuthorizationController *controller;
@property(nonatomic) BOOL settled;
@property(nonatomic) BOOL cancelRequested;
/// The manager that asks the person for the authorization: held until the ceremony is over, as the system's
/// question can outlive the call that made it.
@property(nonatomic, strong) id authorizationManager;
- (void)finish:(NSDictionary *)answer;
- (void)cancel;
@end

static NSString *attachmentName(ASAuthorizationPublicKeyCredentialAttachment attachment) API_AVAILABLE(macos(13.5)) {
  return attachment == ASAuthorizationPublicKeyCredentialAttachmentPlatform ? @"platform" : @"cross-platform";
}

@implementation PasskeyCeremony

- (ASPresentationAnchor)presentationAnchorForAuthorizationController:(ASAuthorizationController *)controller {
  return self.window;
}

- (void)finish:(NSDictionary *)answer {
  if (self.settled) return;
  self.settled = YES;
  self.controller.delegate = nil;
  self.controller.presentationContextProvider = nil;
  self.controller = nil;
  self.authorizationManager = nil;
  if (activeCeremony == self) activeCeremony = nil;
  [self.reply send:jsonOf(answer)];
}

- (void)cancel {
  if (self.settled) return;
  self.cancelRequested = YES;
  if (self.controller != nil) {
    // The delegate is told, with the "cancelled" error, and finishes.
    if (@available(macOS 13.0, *)) [self.controller cancel];
  } else {
    [self finish:failure(@"cancelled")];
  }
}

- (void)authorizationController:(ASAuthorizationController *)controller didCompleteWithError:(NSError *)error {
  [self finish:failure(self.cancelRequested ? @"cancelled" : @"failed", error)];
}

- (void)authorizationController:(ASAuthorizationController *)controller
    didCompleteWithAuthorization:(ASAuthorization *)authorization {
  id credential = authorization.credential;
  if (![credential conformsToProtocol:@protocol(ASPublicKeyCredential)]) {
    [self finish:failure(@"unexpected-credential")];
    return;
  }
  id<ASPublicKeyCredential> key = credential;
  NSString *attachment = @"cross-platform";
  NSArray *transports = @[];
  if (@available(macOS 13.5, *)) {
    if ([credential isKindOfClass:[ASAuthorizationPlatformPublicKeyCredentialRegistration class]]) {
      attachment = attachmentName([(ASAuthorizationPlatformPublicKeyCredentialRegistration *)credential attachment]);
    } else if ([credential isKindOfClass:[ASAuthorizationPlatformPublicKeyCredentialAssertion class]]) {
      attachment = attachmentName([(ASAuthorizationPlatformPublicKeyCredentialAssertion *)credential attachment]);
    }
  }
  if (@available(macOS 14.5, *)) {
    if ([credential isKindOfClass:[ASAuthorizationSecurityKeyPublicKeyCredentialRegistration class]]) {
      transports = [(ASAuthorizationSecurityKeyPublicKeyCredentialRegistration *)credential transports] ?: @[];
    }
  }
  NSMutableDictionary *result = [@{
    @"id" : encodeBase64Url(key.credentialID),
    @"attachment" : attachment,
    @"clientDataJSON" : encodeBase64Url(key.rawClientDataJSON),
  } mutableCopy];
  if ([credential conformsToProtocol:@protocol(ASAuthorizationPublicKeyCredentialRegistration)]) {
    id<ASAuthorizationPublicKeyCredentialRegistration> registration = credential;
    result[@"attestationObject"] = encodeBase64Url(registration.rawAttestationObject);
    result[@"transports"] = transports;
  } else if ([credential conformsToProtocol:@protocol(ASAuthorizationPublicKeyCredentialAssertion)]) {
    id<ASAuthorizationPublicKeyCredentialAssertion> assertion = credential;
    result[@"authenticatorData"] = encodeBase64Url(assertion.rawAuthenticatorData);
    result[@"signature"] = encodeBase64Url(assertion.signature);
    result[@"userHandle"] = assertion.userID.length > 0 ? encodeBase64Url(assertion.userID) : (id)[NSNull null];
  } else {
    [self finish:failure(@"unexpected-credential")];
    return;
  }
  [self finish:@{ @"ok" : @YES, @"credential" : result }];
}

@end

#pragma mark - Making Apple's requests from one request of the page

static ASAuthorizationPublicKeyCredentialUserVerificationPreference verificationOf(NSString *name) {
  if ([name isEqualToString:@"required"]) return ASAuthorizationPublicKeyCredentialUserVerificationPreferenceRequired;
  if ([name isEqualToString:@"discouraged"]) return ASAuthorizationPublicKeyCredentialUserVerificationPreferenceDiscouraged;
  return ASAuthorizationPublicKeyCredentialUserVerificationPreferencePreferred;
}

static ASAuthorizationPublicKeyCredentialAttestationKind attestationOf(NSString *name) {
  if ([name isEqualToString:@"direct"]) return ASAuthorizationPublicKeyCredentialAttestationKindDirect;
  if ([name isEqualToString:@"indirect"]) return ASAuthorizationPublicKeyCredentialAttestationKindIndirect;
  if ([name isEqualToString:@"enterprise"]) return ASAuthorizationPublicKeyCredentialAttestationKindEnterprise;
  return ASAuthorizationPublicKeyCredentialAttestationKindNone;
}

static ASAuthorizationPublicKeyCredentialResidentKeyPreference residentKeyOf(NSString *name) {
  if ([name isEqualToString:@"required"]) return ASAuthorizationPublicKeyCredentialResidentKeyPreferenceRequired;
  if ([name isEqualToString:@"discouraged"]) return ASAuthorizationPublicKeyCredentialResidentKeyPreferenceDiscouraged;
  return ASAuthorizationPublicKeyCredentialResidentKeyPreferencePreferred;
}

static NSArray<ASAuthorizationSecurityKeyPublicKeyCredentialDescriptorTransport> *transportsOf(NSArray *names)
    API_AVAILABLE(macos(14.4)) {
  NSMutableArray *transports = [NSMutableArray array];
  for (id name in names) {
    if ([name isEqual:@"usb"]) [transports addObject:ASAuthorizationSecurityKeyPublicKeyCredentialDescriptorTransportUSB];
    if ([name isEqual:@"nfc"]) [transports addObject:ASAuthorizationSecurityKeyPublicKeyCredentialDescriptorTransportNFC];
    if ([name isEqual:@"ble"]) [transports addObject:ASAuthorizationSecurityKeyPublicKeyCredentialDescriptorTransportBluetooth];
  }
  // A key that says nothing of how it connects may be reached in any of the ways of this Mac.
  return transports.count > 0 ? transports : ASAuthorizationAllSupportedPublicKeyCredentialDescriptorTransports();
}

/// The requests of Apple's API for one request of the page, for the platform (the system's passkeys, a phone)
/// when `platform` is true, and for security keys. Empty when the request cannot be made of any of them.
static NSArray<ASAuthorizationRequest *> *makeRequests(NSDictionary *input, BOOL creating, BOOL platform)
    API_AVAILABLE(macos(13.5)) {
  NSString *rpId = stringOf(input[@"rpId"]);
  NSString *origin = stringOf(input[@"origin"]);
  NSData *challenge = decodeBase64Url(stringOf(input[@"challenge"]));
  if (rpId.length == 0 || origin.length == 0 || challenge.length == 0) return @[];

  ASPublicKeyCredentialClientData *client = [[ASPublicKeyCredentialClientData alloc] initWithChallenge:challenge origin:origin];
  NSString *topOrigin = stringOf(input[@"topOrigin"]);
  if (topOrigin.length > 0) client.topOrigin = topOrigin;
  client.crossOrigin = [input[@"crossOrigin"] boolValue] ? ASPublicKeyCredentialClientDataCrossOriginValueCrossOrigin
                                                          : ASPublicKeyCredentialClientDataCrossOriginValueSameOriginWithAncestors;

  NSString *attachment = stringOf(input[@"attachment"]);
  BOOL wantsPlatform = platform && ![attachment isEqualToString:@"cross-platform"];
  BOOL wantsSecurityKey = ![attachment isEqualToString:@"platform"];
  ASAuthorizationPublicKeyCredentialUserVerificationPreference verification = verificationOf(stringOf(input[@"userVerification"]));
  BOOL hybrid = [input[@"hybrid"] boolValue];
  NSArray *credentials = arrayOf(input[@"credentials"]) ?: @[];

  NSDictionary *user = dictionaryOf(input[@"user"]);
  NSData *userId = decodeBase64Url(stringOf(user[@"id"]));
  NSString *userName = stringOf(user[@"name"]);
  NSString *displayName = stringOf(user[@"displayName"]);
  NSArray *algorithms = arrayOf(input[@"algorithms"]) ?: @[];

  NSMutableArray<ASAuthorizationRequest *> *requests = [NSMutableArray array];

  if (wantsPlatform) {
    NSMutableArray *descriptors = [NSMutableArray array];
    for (NSDictionary *credential in credentials) {
      NSData *identifier = decodeBase64Url(stringOf(credential[@"id"]));
      if (identifier.length > 0) [descriptors addObject:[[ASAuthorizationPlatformPublicKeyCredentialDescriptor alloc] initWithCredentialID:identifier]];
    }
    ASAuthorizationPlatformPublicKeyCredentialProvider *provider =
        [[ASAuthorizationPlatformPublicKeyCredentialProvider alloc] initWithRelyingPartyIdentifier:rpId];
    if (creating) {
      // The passkeys of the system are ES256, which is -7.
      if ([algorithms containsObject:@(-7)] && userId.length > 0 && userName.length > 0) {
        ASAuthorizationPlatformPublicKeyCredentialRegistrationRequest *request =
            [provider createCredentialRegistrationRequestWithClientData:client name:userName userID:userId];
        request.displayName = displayName;
        request.excludedCredentials = descriptors;
        request.userVerificationPreference = verification;
        request.attestationPreference = attestationOf(stringOf(input[@"attestation"]));
        request.shouldShowHybridTransport = hybrid;
        [requests addObject:request];
      }
    } else {
      ASAuthorizationPlatformPublicKeyCredentialAssertionRequest *request = [provider createCredentialAssertionRequestWithClientData:client];
      request.allowedCredentials = descriptors;
      request.userVerificationPreference = verification;
      request.shouldShowHybridTransport = hybrid;
      [requests addObject:request];
    }
  }

  if (wantsSecurityKey && securityKeyApiExists()) {
    if (@available(macOS 14.4, *)) {
      NSMutableArray *descriptors = [NSMutableArray array];
      for (NSDictionary *credential in credentials) {
        NSData *identifier = decodeBase64Url(stringOf(credential[@"id"]));
        if (identifier.length == 0) continue;
        [descriptors addObject:[[ASAuthorizationSecurityKeyPublicKeyCredentialDescriptor alloc]
                                   initWithCredentialID:identifier
                                             transports:transportsOf(arrayOf(credential[@"transports"]))]];
      }
      ASAuthorizationSecurityKeyPublicKeyCredentialProvider *provider =
          [[ASAuthorizationSecurityKeyPublicKeyCredentialProvider alloc] initWithRelyingPartyIdentifier:rpId];
      if (creating) {
        if (algorithms.count > 0 && userId.length > 0 && userName.length > 0) {
          ASAuthorizationSecurityKeyPublicKeyCredentialRegistrationRequest *request =
              [provider createCredentialRegistrationRequestWithClientData:client
                                                              displayName:displayName ?: userName
                                                                     name:userName
                                                                   userID:userId];
          NSMutableArray *parameters = [NSMutableArray array];
          for (id algorithm in algorithms) {
            [parameters addObject:[[ASAuthorizationPublicKeyCredentialParameters alloc] initWithAlgorithm:[algorithm integerValue]]];
          }
          request.credentialParameters = parameters;
          request.excludedCredentials = descriptors;
          request.userVerificationPreference = verification;
          request.residentKeyPreference = residentKeyOf(stringOf(input[@"residentKey"]));
          request.attestationPreference = attestationOf(stringOf(input[@"attestation"]));
          [requests addObject:request];
        }
      } else {
        ASAuthorizationSecurityKeyPublicKeyCredentialAssertionRequest *request =
            [provider createCredentialAssertionRequestWithClientData:client];
        request.allowedCredentials = descriptors;
        request.userVerificationPreference = verification;
        [requests addObject:request];
      }
    }
  }
  return requests;
}

/// Shows the system's sheet for these requests over the window.
static void present(PasskeyCeremony *ceremony, NSArray<ASAuthorizationRequest *> *requests) {
  ceremony.controller = [[ASAuthorizationController alloc] initWithAuthorizationRequests:requests];
  ceremony.controller.delegate = ceremony;
  ceremony.controller.presentationContextProvider = ceremony;
  // The modal sheet, not `preferImmediatelyAvailableCredentials`: that one would hide the phone's QR code.
  [ceremony.controller performRequests];
}

/// Begins a ceremony that `perform` made and registered: it may have been cancelled meanwhile.
static void start(NSDictionary *input, PasskeyCeremony *ceremony) API_AVAILABLE(macos(13.5)) {
  if (gTornDown) return;
  if (ceremony.settled || ceremony.cancelRequested) {
    [ceremony finish:failure(@"cancelled")];
    return;
  }
  @try {
    // The person is asked once whether this app may use the passkeys of the system. Until it is answered,
    // and when the answer is no, only security keys can be reached.
    ASAuthorizationWebBrowserPublicKeyCredentialManager *manager = [[ASAuthorizationWebBrowserPublicKeyCredentialManager alloc] init];
    ceremony.authorizationManager = manager;
    void (^perform)(BOOL) = ^(BOOL platform) {
      if (gTornDown) return;
      if (ceremony.settled || ceremony.cancelRequested) {
        [ceremony finish:failure(@"cancelled")];
        return;
      }
      NSArray<ASAuthorizationRequest *> *requests = makeRequests(input, ceremony.creating, platform);
      if (requests.count == 0) {
        [ceremony finish:failure(platform ? @"unsupported" : @"platform-denied")];
        return;
      }
      @try {
        present(ceremony, requests);
      } @catch (NSException *exception) {
        [ceremony finish:failure(@"exception")];
      }
    };
    ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationState state = manager.authorizationStateForPlatformCredentials;
    if (state == ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateNotDetermined) {
      [manager requestAuthorizationForPublicKeyCredentials:^(ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationState answer) {
        dispatch_async(dispatch_get_main_queue(), ^{
          perform(answer == ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateAuthorized);
        });
      }];
    } else {
      perform(state == ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateAuthorized);
    }
  } @catch (NSException *exception) {
    [ceremony finish:failure(@"exception")];
  }
}

#pragma mark - The functions of the module

/// status(): what this Mac and this build can do, as JSON. Asks the person nothing and shows nothing.
static napi_value status(napi_env env, napi_callback_info) {
  NSString *text = jsonOf(@{
    @"platformApi" : @(platformApiExists()),
    @"securityKeyApi" : @(securityKeyApiExists()),
    @"entitled" : @(hasEntitlement()),
    @"authorization" : currentAuthorization(),
  });
  napi_value result;
  napi_create_string_utf8(env, text.UTF8String, NAPI_AUTO_LENGTH, &result);
  return result;
}

/// requestAuthorization(callback): asks the person, once, whether this app may use the passkeys of the system,
/// when they have not been asked. The callback is given the state: "authorized", "denied" or "unavailable".
static napi_value requestAuthorization(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr);
  PasskeyReply *reply = argc == 1 ? replyFrom(env, argv[0], "passkeys-authorization") : nil;
  if (reply == nil) {
    napi_throw_type_error(env, nullptr, "requestAuthorization(callback) needs a function");
    return nullptr;
  }
  if (!platformApiExists() || !hasEntitlement()) {
    sendLater(reply, @"unavailable");
  } else if (@available(macOS 13.3, *)) {
    ASAuthorizationWebBrowserPublicKeyCredentialManager *manager = [[ASAuthorizationWebBrowserPublicKeyCredentialManager alloc] init];
    if (manager.authorizationStateForPlatformCredentials == ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationStateNotDetermined) {
      // The system's question can outlive this call: the manager is kept until it has been answered.
      static NSMutableSet *askers = [NSMutableSet new];
      [askers addObject:manager];
      [manager requestAuthorizationForPublicKeyCredentials:^(ASAuthorizationWebBrowserPublicKeyCredentialManagerAuthorizationState state) {
        NSString *name = authorizationName(state);
        dispatch_async(dispatch_get_main_queue(), ^{
          [askers removeObject:manager];
          [reply send:name];
        });
      }];
    } else {
      sendLater(reply, authorizationName(manager.authorizationStateForPlatformCredentials));
    }
  }
  napi_value undefined;
  napi_get_undefined(env, &undefined);
  return undefined;
}

/// perform(requestJson, windowHandle, callback): makes one request and calls back with the answer as JSON:
/// `{ok: true, credential}` or `{ok: false, reason, code?, domain?}`. `windowHandle` is the Buffer that
/// `BrowserWindow.getNativeWindowHandle()` gives: the window the system's sheet is shown over.
static napi_value perform(napi_env env, napi_callback_info info) {
  size_t argc = 3;
  napi_value argv[3];
  napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr);
  NSString *text = argc == 3 ? textArgument(env, argv[0]) : nil;
  NSDictionary *input = text != nil ? dictionaryOf([NSJSONSerialization JSONObjectWithData:[text dataUsingEncoding:NSUTF8StringEncoding]
                                                                                   options:0
                                                                                     error:nil])
                                    : nil;
  void *handle = nullptr;
  size_t handleSize = 0;
  bool isBuffer = false;
  if (argc == 3) napi_is_buffer(env, argv[1], &isBuffer);
  if (isBuffer) napi_get_buffer_info(env, argv[1], &handle, &handleSize);
  // The thread-safe function is made last, so that a call that is refused leaves none behind.
  PasskeyReply *reply = (input != nil && handle != nullptr && handleSize == sizeof(void *)) ? replyFrom(env, argv[2], "passkeys-request") : nil;
  if (reply == nil) {
    napi_throw_type_error(env, nullptr, "perform(requestJson, windowHandle, callback) needs a JSON text, a window handle and a function");
    return nullptr;
  }
  napi_value undefined;
  napi_get_undefined(env, &undefined);

  NSView *view = (__bridge NSView *)(*(void **)handle);
  NSWindow *window = view.window;
  if (!platformApiExists() || !hasEntitlement()) {
    sendLater(reply, jsonOf(failure(@"unavailable")));
    return undefined;
  }
  if (activeCeremony != nil) {
    sendLater(reply, jsonOf(failure(@"busy")));
    return undefined;
  }
  if (window == nil || !window.visible) {
    sendLater(reply, jsonOf(failure(@"no-window")));
    return undefined;
  }
  if (@available(macOS 13.5, *)) {
    // The ceremony is registered at once, so that a cancel that comes before it has started finds it, and a
    // second request is refused as busy. It is started from the main queue, so that every answer, and every
    // refusal, comes after this call returned.
    PasskeyCeremony *ceremony = [PasskeyCeremony new];
    ceremony.identifier = stringOf(input[@"id"]) ?: @"";
    ceremony.creating = [stringOf(input[@"operation"]) isEqualToString:@"create"];
    ceremony.reply = reply;
    ceremony.window = window;
    activeCeremony = ceremony;
    dispatch_async(dispatch_get_main_queue(), ^{ start(input, ceremony); });
  } else {
    sendLater(reply, jsonOf(failure(@"unavailable")));
  }
  return undefined;
}

/// cancel(id): closes the sheet of this request, when it is the one on the screen. Its answer is still given.
static napi_value cancel(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, nullptr, nullptr);
  NSString *identifier = argc == 1 ? textArgument(env, argv[0]) : nil;
  PasskeyCeremony *ceremony = activeCeremony;
  if (identifier != nil && ceremony != nil && [ceremony.identifier isEqualToString:identifier]) {
    [ceremony cancel];
  }
  napi_value undefined;
  napi_get_undefined(env, &undefined);
  return undefined;
}

static void cleanUp(void *) {
  gTornDown = true;
  PasskeyCeremony *ceremony = activeCeremony;
  activeCeremony = nil;
  if (ceremony != nil) {
    ceremony.settled = YES;
    ceremony.controller.delegate = nil;
    ceremony.controller.presentationContextProvider = nil;
    if (@available(macOS 13.0, *)) [ceremony.controller cancel];
    // The thread-safe function goes with the environment.
    ceremony.reply.function = nullptr;
  }
}

static napi_value init(napi_env env, napi_value exports) {
  napi_add_env_cleanup_hook(env, cleanUp, nullptr);
  napi_property_descriptor properties[] = {
      {"status", nullptr, status, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"requestAuthorization", nullptr, requestAuthorization, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"perform", nullptr, perform, nullptr, nullptr, nullptr, napi_default, nullptr},
      {"cancel", nullptr, cancel, nullptr, nullptr, nullptr, napi_default, nullptr},
  };
  napi_define_properties(env, exports, sizeof(properties) / sizeof(properties[0]), properties);
  return exports;
}

NAPI_MODULE(construct_passkeys, init)
