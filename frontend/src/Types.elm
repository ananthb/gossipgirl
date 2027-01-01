module Types exposing
    ( Bootstrap
    , DigestDryRunResult
    , DigestLastRun
    , DigestRule
    , FetchedItem
    , InputSource
    , InstagramOAuthStart
    , Issue
    , IssueVariant
    , ListBranding
    , Org
    , OrgBilling
    , OutputChannel
    , PaymentRecord
    , Permissions
    , SenderAccount
    , Stats
    , Subscriber
    , TeamUser
    , TestFetchResult
    , UploadedMedia
    , User
    , bootstrapDecoder
    , canDraftOutput
    , canPublishAllOutputs
    , canPublishOutput
    , canReadInput
    , digestDryRunDecoder
    , digestLastRunDecoder
    , digestRuleDecoder
    , emptyPermissions
    , fetchedItemDecoder
    , inputSourceDecoder
    , instagramOAuthStartDecoder
    , issueDecoder
    , issueVariantDecoder
    , orgBillingDecoder
    , orgDecoder
    , outputChannelDecoder
    , paymentRecordDecoder
    , permissionsDecoder
    , senderAccountDecoder
    , subscriberDecoder
    , teamUserDecoder
    , testFetchResultDecoder
    , uploadedMediaDecoder
    )

{-| Core domain types, permission predicates, and JSON decoders.
-}

import Json.Decode as D exposing (Decoder)


type alias Org =
    { id : String
    , name : String
    , slug : String
    , currency : String
    , creditsBalance : Int
    , billingExempt : Bool
    , canAdmin : Bool
    , canBilling : Bool
    }


type alias PaymentRecord =
    { id : String
    , paymentId : String
    , orderId : String
    , amount : Int
    , credits : Int
    , currency : String
    , status : String
    , createdAt : String
    }


type alias OrgBilling =
    { orgId : String
    , name : String
    , currency : String
    , creditsBalance : Int
    , billingExempt : Bool
    , billingEnabled : Bool
    , razorpayKeyId : Maybe String
    , payments : List PaymentRecord
    }


type alias Bootstrap =
    { appName : String
    , supportEmail : String
    , operatorName : String
    , operatorUrl : String
    , authenticated : Bool
    , devMode : Bool
    , whatsappEnabled : Bool
    , billingEnabled : Bool
    , loginUrl : String
    , orgs : List Org
    , user : Maybe User
    , permissions : Permissions
    , stats : Stats
    }


type alias User =
    { id : String
    , email : String
    , name : String
    , isAdmin : Bool
    }


type alias Permissions =
    { orgAdminIds : List String
    , orgBillingIds : List String
    , inputReadIds : List String
    , outputDraftIds : List String
    , outputPublishIds : List String
    , subscriberManageIds : List String
    }


type alias Stats =
    { inputs : Int
    , outputs : Int
    , subscribers : Int
    , issues : Int
    , digests : Int
    }


type alias InputSource =
    { id : String
    , name : String
    , kind : String
    , accountId : Maybe String
    , provider : String
    , baseUrl : String
    , repo : String
    , branch : String
    , contentGlob : String
    , includeSections : String
    , siteBaseUrl : String
    , igUserId : String
    , phoneNumberId : String
    , allowedSenders : List String
    , channelId : String
    , hasToken : Bool
    , enabled : Bool
    , lastCheckedAt : Maybe String
    , lastStatus : Maybe String
    , createdAt : String
    }


type alias InstagramOAuthStart =
    { enabled : Bool
    , authUrl : Maybe String
    , redirectUri : String
    }


type alias FetchedItem =
    { title : String
    , url : String
    , date : String
    , summary : String
    , path : String
    }


type alias TestFetchResult =
    { inputId : String
    , ok : Bool
    , count : Int
    , items : List FetchedItem
    , message : String
    }


type alias UploadedMedia =
    { key : String
    , url : String
    , contentType : String
    , size : Int
    }


type alias SenderAccount =
    { id : String
    , name : String
    , channel : String
    , provider : String
    , deliveryMode : String
    , externalId : String
    , displayAddress : String
    , hasSecret : Bool
    , enabled : Bool
    , status : String
    }


type alias ListBranding =
    { brandName : String
    , logoUrl : String
    , accentColor : String
    , siteUrl : String
    , footerText : String
    }


type alias OutputChannel =
    { id : String
    , name : String
    , slug : String
    , description : String
    , fromName : String
    , fromEmail : String
    , replyTo : Maybe String
    , optin : String
    , publicSignup : Bool
    , branding : ListBranding
    , subscriberCount : Maybe Int
    , accountIds : List String
    , accounts : List SenderAccount
    , createdAt : String
    }


type alias IssueVariant =
    { channel : String
    , subject : String
    , bodyMarkdown : String
    , bodyText : String
    , templateName : String
    , templateLang : String
    , templateParams : List String
    , buttonUrlParam : String
    , mediaUrls : List String
    }


type alias Issue =
    { id : String
    , subject : String
    , bodyMarkdown : String
    , status : String
    , outputIds : List String
    , variants : List IssueVariant
    , sentCount : Int
    , totalRecipients : Int
    , createdAt : String
    , publishedAt : Maybe String
    }


type alias DigestLastRun =
    { status : String
    , itemsFound : Int
    , issueId : Maybe String
    , error : Maybe String
    , startedAt : String
    , finishedAt : Maybe String
    }


type alias DigestRule =
    { id : String
    , name : String
    , inputIds : List String
    , outputIds : List String
    , filterMode : String
    , upcomingDays : Int
    , cronSchedule : String
    , aiEnabled : Bool
    , aiPrompt : String
    , approvalMode : String
    , subjectTemplate : String
    , enabled : Bool
    , lastRunAt : Maybe String
    , lastRun : Maybe DigestLastRun
    }


type alias DigestDryRunResult =
    { digestId : String
    , skippedEmpty : Bool
    , itemCount : Int
    , items : List FetchedItem
    , draftedSubject : String
    , draftedBody : String
    , usedAi : Bool
    , status : String
    }


type alias Subscription =
    { outputId : String
    , status : String
    }


type alias Subscriber =
    { id : String
    , email : String
    , whatsapp : String
    , name : String
    , status : String
    , subscriptions : List Subscription
    , createdAt : String
    }


type alias TeamUser =
    { id : String
    , email : String
    , name : String
    , isAdmin : Bool
    , permissions : Permissions
    }


emptyPermissions : Permissions
emptyPermissions =
    { orgAdminIds = []
    , orgBillingIds = []
    , inputReadIds = []
    , outputDraftIds = []
    , outputPublishIds = []
    , subscriberManageIds = []
    }



-- PERMISSIONS


canReadInput : Maybe User -> Permissions -> String -> Bool
canReadInput maybeUser perms inputId =
    case maybeUser of
        Just u ->
            u.isAdmin || List.member inputId perms.inputReadIds

        Nothing ->
            False


canDraftOutput : Maybe User -> Permissions -> String -> Bool
canDraftOutput maybeUser perms outputId =
    case maybeUser of
        Just u ->
            u.isAdmin
                || List.member outputId perms.outputDraftIds
                || List.member outputId perms.outputPublishIds

        Nothing ->
            False


canPublishOutput : Maybe User -> Permissions -> String -> Bool
canPublishOutput maybeUser perms outputId =
    case maybeUser of
        Just u ->
            u.isAdmin || List.member outputId perms.outputPublishIds

        Nothing ->
            False


canPublishAllOutputs : Maybe User -> Permissions -> List String -> Bool
canPublishAllOutputs maybeUser perms outputIds =
    case maybeUser of
        Just u ->
            if u.isAdmin then
                True

            else
                not (List.isEmpty outputIds)
                    && List.all (\oid -> List.member oid perms.outputPublishIds) outputIds

        Nothing ->
            False



-- DECODER HELPERS


fieldEither : String -> String -> Decoder a -> Decoder a
fieldEither primary fallback dec =
    D.oneOf
        [ D.field primary dec
        , D.field fallback dec
        ]


optFieldEither : String -> String -> Decoder a -> a -> Decoder a
optFieldEither primary fallback dec defaultVal =
    D.oneOf
        [ D.field primary dec
        , D.field fallback dec
        , D.succeed defaultVal
        ]


maybeFieldEither : String -> String -> Decoder a -> Decoder (Maybe a)
maybeFieldEither primary fallback dec =
    D.oneOf
        [ D.field primary (D.nullable dec)
        , D.field fallback (D.nullable dec)
        , D.succeed Nothing
        ]


andMap : Decoder a -> Decoder (a -> b) -> Decoder b
andMap =
    D.map2 (|>)



-- DECODERS


orgDecoder : Decoder Org
orgDecoder =
    D.succeed Org
        |> andMap (D.field "id" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap (optFieldEither "slug" "slug" D.string "")
        |> andMap (optFieldEither "currency" "currency" D.string "USD")
        |> andMap (optFieldEither "creditsBalance" "credits_balance" D.int 0)
        |> andMap (optFieldEither "billingExempt" "billing_exempt" D.bool False)
        |> andMap (optFieldEither "canAdmin" "can_admin" D.bool False)
        |> andMap (optFieldEither "canBilling" "can_billing" D.bool False)


paymentRecordDecoder : Decoder PaymentRecord
paymentRecordDecoder =
    D.succeed PaymentRecord
        |> andMap (D.field "id" D.string)
        |> andMap (optFieldEither "razorpay_payment_id" "razorpayPaymentId" D.string "")
        |> andMap (optFieldEither "razorpay_order_id" "razorpayOrderId" D.string "")
        |> andMap (optFieldEither "amount" "amount" D.int 0)
        |> andMap (optFieldEither "credits" "credits" D.int 0)
        |> andMap (optFieldEither "currency" "currency" D.string "USD")
        |> andMap (optFieldEither "status" "status" D.string "")
        |> andMap (optFieldEither "created_at" "createdAt" D.string "")


orgBillingDecoder : Decoder OrgBilling
orgBillingDecoder =
    D.succeed OrgBilling
        |> andMap (D.field "orgId" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap (optFieldEither "currency" "currency" D.string "USD")
        |> andMap (optFieldEither "creditsBalance" "credits_balance" D.int 0)
        |> andMap (optFieldEither "billingExempt" "billing_exempt" D.bool False)
        |> andMap (optFieldEither "billingEnabled" "billing_enabled" D.bool False)
        |> andMap (maybeFieldEither "razorpayKeyId" "razorpay_key_id" D.string)
        |> andMap (optFieldEither "payments" "payments" (D.list paymentRecordDecoder) [])


bootstrapDecoder : Decoder Bootstrap
bootstrapDecoder =
    D.succeed Bootstrap
        |> andMap (optFieldEither "appName" "app_name" D.string "GossipGirl")
        |> andMap (optFieldEither "supportEmail" "support_email" D.string "")
        |> andMap (optFieldEither "operatorName" "operator_name" D.string "")
        |> andMap (optFieldEither "operatorUrl" "operator_url" D.string "")
        |> andMap (optFieldEither "authenticated" "authenticated" D.bool False)
        |> andMap (optFieldEither "devMode" "dev_mode" D.bool False)
        |> andMap (optFieldEither "whatsappEnabled" "whatsapp_enabled" D.bool False)
        |> andMap (optFieldEither "billingEnabled" "billing_enabled" D.bool False)
        |> andMap (optFieldEither "loginUrl" "login_url" D.string "/auth/login")
        |> andMap (optFieldEither "orgs" "orgs" (D.list orgDecoder) [])
        |> andMap (maybeFieldEither "user" "user" userDecoder)
        |> andMap (optFieldEither "permissions" "permissions" permissionsDecoder emptyPermissions)
        |> andMap (optFieldEither "stats" "stats" statsDecoder { inputs = 0, outputs = 0, subscribers = 0, issues = 0, digests = 0 })


adminDecoder : Decoder Bool
adminDecoder =
    D.oneOf
        [ fieldEither "isAdmin" "is_admin" D.bool
        , D.field "role" D.string |> D.map (\r -> r == "admin" || r == "owner")
        , D.succeed False
        ]


userDecoder : Decoder User
userDecoder =
    D.succeed User
        |> andMap (D.field "id" D.string)
        |> andMap (D.field "email" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap adminDecoder


permissionsDecoder : Decoder Permissions
permissionsDecoder =
    D.succeed Permissions
        |> andMap (optFieldEither "orgAdminIds" "org_admin_ids" (D.list D.string) [])
        |> andMap (optFieldEither "orgBillingIds" "org_billing_ids" (D.list D.string) [])
        |> andMap (optFieldEither "inputReadIds" "input_read_ids" (D.list D.string) [])
        |> andMap (optFieldEither "outputDraftIds" "output_draft_ids" (D.list D.string) [])
        |> andMap (optFieldEither "outputPublishIds" "output_publish_ids" (D.list D.string) [])
        |> andMap (optFieldEither "subscriberManageIds" "subscriber_manage_ids" (D.list D.string) [])


statsDecoder : Decoder Stats
statsDecoder =
    D.succeed Stats
        |> andMap (optFieldEither "inputs" "inputs" D.int 0)
        |> andMap (optFieldEither "outputs" "outputs" D.int 0)
        |> andMap (optFieldEither "subscribers" "subscribers" D.int 0)
        |> andMap (optFieldEither "issues" "issues" D.int 0)
        |> andMap (optFieldEither "digests" "digests" D.int 0)


inputSourceDecoder : Decoder InputSource
inputSourceDecoder =
    let
        config key decoder default =
            D.oneOf
                [ D.at [ "config", key ] decoder
                , D.field key decoder
                , D.succeed default
                ]
    in
    D.succeed InputSource
        |> andMap (D.field "id" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap (optFieldEither "kind" "kind" D.string "hugo_git")
        |> andMap (maybeFieldEither "accountId" "account_id" D.string)
        |> andMap (config "provider" D.string "github")
        |> andMap (config "apiBase" D.string "")
        |> andMap (config "repo" D.string "")
        |> andMap (config "branch" D.string "main")
        |> andMap (config "contentPaths" (D.list D.string |> D.map (String.join ", ")) "content")
        |> andMap (config "includeSections" (D.list D.string |> D.map (String.join ", ")) "")
        |> andMap (config "siteBaseUrl" D.string "")
        |> andMap (config "igUserId" D.string "")
        |> andMap (config "phoneNumberId" D.string "")
        |> andMap (config "allowedSenders" (D.list D.string) [])
        |> andMap (config "channelId" D.string "")
        |> andMap (optFieldEither "hasSecret" "hasToken" D.bool False)
        |> andMap (optFieldEither "enabled" "enabled" D.bool True)
        |> andMap (maybeFieldEither "lastCheckedAt" "last_checked_at" D.string)
        |> andMap (maybeFieldEither "lastStatus" "last_status" D.string)
        |> andMap (optFieldEither "createdAt" "created_at" D.string "")


instagramOAuthStartDecoder : Decoder InstagramOAuthStart
instagramOAuthStartDecoder =
    D.succeed InstagramOAuthStart
        |> andMap (optFieldEither "enabled" "enabled" D.bool False)
        |> andMap (maybeFieldEither "authUrl" "auth_url" D.string)
        |> andMap (optFieldEither "redirectUri" "redirect_uri" D.string "")


fetchedItemDecoder : Decoder FetchedItem
fetchedItemDecoder =
    D.succeed FetchedItem
        |> andMap (optFieldEither "title" "title" D.string "(Untitled)")
        |> andMap (optFieldEither "url" "url" D.string "")
        |> andMap (optFieldEither "eventDate" "publishedAt" D.string "")
        |> andMap (optFieldEither "summary" "summary" D.string "")
        |> andMap (optFieldEither "itemKey" "path" D.string "")


testFetchResultDecoder : String -> Decoder TestFetchResult
testFetchResultDecoder fallbackId =
    D.succeed TestFetchResult
        |> andMap (optFieldEither "inputId" "input_id" D.string fallbackId)
        |> andMap (optFieldEither "ok" "ok" D.bool True)
        |> andMap (optFieldEither "itemCount" "count" D.int 0)
        |> andMap (optFieldEither "items" "items" (D.list fetchedItemDecoder) [])
        |> andMap (optFieldEither "message" "message" D.string "")


uploadedMediaDecoder : Decoder UploadedMedia
uploadedMediaDecoder =
    D.succeed UploadedMedia
        |> andMap (D.field "key" D.string)
        |> andMap (D.field "url" D.string)
        |> andMap (optFieldEither "contentType" "content_type" D.string "")
        |> andMap (optFieldEither "size" "size" D.int 0)


senderAccountDecoder : Decoder SenderAccount
senderAccountDecoder =
    D.succeed SenderAccount
        |> andMap (D.field "id" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap (optFieldEither "channel" "channel" D.string "email")
        |> andMap (optFieldEither "provider" "provider" D.string "cloudflare_email")
        |> andMap (optFieldEither "deliveryMode" "delivery_mode" D.string "direct")
        |> andMap (optFieldEither "externalId" "external_id" D.string "")
        |> andMap (optFieldEither "displayAddress" "display_address" D.string "")
        |> andMap (optFieldEither "hasSecret" "has_secret" D.bool False)
        |> andMap (optFieldEither "enabled" "enabled" D.bool True)
        |> andMap (optFieldEither "status" "status" D.string "active")


emptyBranding : ListBranding
emptyBranding =
    { brandName = ""
    , logoUrl = ""
    , accentColor = ""
    , siteUrl = ""
    , footerText = ""
    }


listBrandingDecoder : Decoder ListBranding
listBrandingDecoder =
    D.succeed ListBranding
        |> andMap (optFieldEither "brandName" "brand_name" D.string "")
        |> andMap (optFieldEither "logoUrl" "logo_url" D.string "")
        |> andMap (optFieldEither "accentColor" "accent_color" D.string "")
        |> andMap (optFieldEither "siteUrl" "site_url" D.string "")
        |> andMap (optFieldEither "footerText" "footer_text" D.string "")


outputChannelDecoder : Decoder OutputChannel
outputChannelDecoder =
    D.succeed OutputChannel
        |> andMap (D.field "id" D.string)
        |> andMap (D.field "name" D.string)
        |> andMap (optFieldEither "slug" "slug" D.string "")
        |> andMap (optFieldEither "description" "description" D.string "")
        |> andMap (optFieldEither "fromName" "from_name" D.string "")
        |> andMap (optFieldEither "fromEmail" "from_email" D.string "")
        |> andMap (maybeFieldEither "replyTo" "reply_to" D.string)
        |> andMap
            (D.oneOf
                [ D.field "doubleOptin" D.bool
                    |> D.map
                        (\v ->
                            if v then
                                "double"

                            else
                                "single"
                        )
                , optFieldEither "optin" "optin" D.string "double"
                ]
            )
        |> andMap (optFieldEither "publicSignup" "public_signup" D.bool True)
        |> andMap (optFieldEither "branding" "branding" listBrandingDecoder emptyBranding)
        |> andMap (maybeFieldEither "subscriberCount" "subscriber_count" D.int)
        |> andMap (optFieldEither "accountIds" "account_ids" (D.list D.string) [])
        |> andMap (optFieldEither "accounts" "accounts" (D.list senderAccountDecoder) [])
        |> andMap (optFieldEither "createdAt" "created_at" D.string "")


issueVariantDecoder : Decoder IssueVariant
issueVariantDecoder =
    D.succeed IssueVariant
        |> andMap (optFieldEither "channel" "channel" D.string "")
        |> andMap (optFieldEither "subject" "subject" D.string "")
        |> andMap (optFieldEither "bodyMarkdown" "body_markdown" D.string "")
        |> andMap (optFieldEither "bodyText" "body_text" D.string "")
        |> andMap (optFieldEither "templateName" "template_name" D.string "")
        |> andMap (optFieldEither "templateLang" "template_lang" D.string "")
        |> andMap (optFieldEither "templateParams" "template_params" (D.list D.string) [])
        |> andMap (optFieldEither "buttonUrlParam" "button_url_param" D.string "")
        |> andMap (optFieldEither "mediaUrls" "media_urls" (D.list D.string) [])


issueDecoder : Decoder Issue
issueDecoder =
    D.succeed Issue
        |> andMap (D.field "id" D.string)
        |> andMap (D.field "subject" D.string)
        |> andMap (optFieldEither "bodyMarkdown" "body_markdown" D.string "")
        |> andMap (optFieldEither "status" "status" D.string "draft")
        |> andMap (optFieldEither "outputIds" "output_ids" (D.list D.string) [])
        |> andMap (optFieldEither "variants" "variants" (D.list issueVariantDecoder) [])
        |> andMap (optFieldEither "sentCount" "sent_count" D.int 0)
        |> andMap (optFieldEither "totalCount" "totalRecipients" D.int 0)
        |> andMap (optFieldEither "createdAt" "created_at" D.string "")
        |> andMap (maybeFieldEither "sentAt" "publishedAt" D.string)


digestLastRunDecoder : Decoder DigestLastRun
digestLastRunDecoder =
    D.succeed DigestLastRun
        |> andMap (optFieldEither "status" "status" D.string "")
        |> andMap (optFieldEither "items_found" "itemsFound" D.int 0)
        |> andMap (maybeFieldEither "issue_id" "issueId" D.string)
        |> andMap (maybeFieldEither "error" "error" D.string)
        |> andMap (optFieldEither "started_at" "startedAt" D.string "")
        |> andMap (maybeFieldEither "finished_at" "finishedAt" D.string)


digestRuleDecoder : Decoder DigestRule
digestRuleDecoder =
    D.succeed DigestRule
        |> andMap (D.field "id" D.string)
        |> andMap (D.field "name" D.string)
        |> andMap (optFieldEither "inputIds" "input_ids" (D.list D.string) [])
        |> andMap (optFieldEither "outputIds" "output_ids" (D.list D.string) [])
        |> andMap (optFieldEither "windowMode" "filter_mode" D.string "published_since_last_run")
        |> andMap (optFieldEither "upcomingDays" "upcoming_days" D.int 7)
        |> andMap (optFieldEither "scheduleCron" "cron_schedule" D.string "0 9 * * 1")
        |> andMap (optFieldEither "useAi" "ai_enabled" D.bool False)
        |> andMap (optFieldEither "systemPrompt" "ai_prompt" D.string "")
        |> andMap (optFieldEither "approvalMode" "approval_mode" D.string "draft")
        |> andMap (optFieldEither "subjectTemplate" "subject_template" D.string "{{name}} — {{date}}")
        |> andMap (optFieldEither "enabled" "enabled" D.bool True)
        |> andMap (maybeFieldEither "lastRunAt" "last_run_at" D.string)
        |> andMap (maybeFieldEither "lastRun" "last_run" digestLastRunDecoder)


digestDryRunDecoder : String -> Decoder DigestDryRunResult
digestDryRunDecoder fallbackId =
    D.succeed DigestDryRunResult
        |> andMap (optFieldEither "digestId" "digest_id" D.string fallbackId)
        |> andMap (optFieldEither "skippedEmpty" "skipped_empty" D.bool False)
        |> andMap (optFieldEither "itemCount" "item_count" D.int 0)
        |> andMap (optFieldEither "items" "items" (D.list fetchedItemDecoder) [])
        |> andMap (optFieldEither "subject" "drafted_subject" D.string "")
        |> andMap (optFieldEither "bodyMarkdown" "drafted_body" D.string "")
        |> andMap (optFieldEither "usedAi" "used_ai" D.bool False)
        |> andMap (optFieldEither "status" "status" D.string "")


subscriberDecoder : Decoder Subscriber
subscriberDecoder =
    D.succeed Subscriber
        |> andMap (D.field "id" D.string)
        |> andMap (optFieldEither "email" "email" D.string "")
        |> andMap (optFieldEither "whatsapp" "whatsapp" D.string "")
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap (optFieldEither "status" "status" D.string "enabled")
        |> andMap
            (D.oneOf
                [ D.field "subscriptions" (D.list (D.map2 Subscription (D.field "outputId" D.string) (D.field "status" D.string)))
                , optFieldEither "outputIds" "output_ids" (D.list D.string) []
                    |> D.map (List.map (\id -> Subscription id "confirmed"))
                ]
            )
        |> andMap (optFieldEither "createdAt" "created_at" D.string "")


teamUserDecoder : Decoder TeamUser
teamUserDecoder =
    D.succeed TeamUser
        |> andMap (D.field "id" D.string)
        |> andMap (D.field "email" D.string)
        |> andMap (optFieldEither "name" "name" D.string "")
        |> andMap adminDecoder
        |> andMap (fieldEither "permissions" "permissions" permissionsDecoder |> D.maybe |> D.map (Maybe.withDefault emptyPermissions))
