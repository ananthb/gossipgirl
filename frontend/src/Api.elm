module Api exposing
    ( createAccount
    , createBillingOrder
    , createDigest
    , createInput
    , createIssue
    , createOrg
    , createOutput
    , createSubscriber
    , deleteAccount
    , deleteDigest
    , deleteInput
    , deleteIssue
    , deleteOutput
    , deleteSubscriber
    , devLogin
    , dryRunDigest
    , getAccounts
    , getBootstrap
    , getDigests
    , getInputs
    , getIssues
    , getOrgBilling
    , getOutputs
    , getSubscribers
    , getUsers
    , httpErrorToString
    , logout
    , publishIssue
    , setOutputAccounts
    , startInstagramOAuth
    , testInput
    , testSendIssue
    , unsubscribe
    , updateAccountName
    , updateDigest
    , updateInput
    , updateIssue
    , updateOrg
    , updateOutput
    , updateOutputBranding
    , updateUserPermissions
    , uploadMedia
    )

{-| HTTP client for the GossipGirl API.

Every mutation request (`POST`, `PUT`, `DELETE`) carries the
`X-GossipGirl-Request: 1` CSRF guard header.

-}

import File exposing (File)
import Http
import Json.Decode as D exposing (Decoder)
import Json.Encode as E
import Types
    exposing
        ( Bootstrap
        , DigestDryRunResult
        , DigestRule
        , InputSource
        , Issue
        , IssueVariant
        , ListBranding
        , Org
        , OrgBilling
        , OutputChannel
        , Permissions
        , SenderAccount
        , Subscriber
        , TeamUser
        , TestFetchResult
        , UploadedMedia
        )
import Url


csrfHeaders : List Http.Header
csrfHeaders =
    [ Http.header "X-GossipGirl-Request" "1" ]


getJson : String -> Decoder a -> (Result Http.Error a -> msg) -> Cmd msg
getJson url decoder toMsg =
    Http.get
        { url = url
        , expect = Http.expectJson toMsg decoder
        }


mutateJson :
    { method : String
    , url : String
    , body : Http.Body
    , decoder : Decoder a
    , toMsg : Result Http.Error a -> msg
    }
    -> Cmd msg
mutateJson cfg =
    Http.request
        { method = cfg.method
        , headers = csrfHeaders
        , url = cfg.url
        , body = cfg.body
        , expect = Http.expectJson cfg.toMsg cfg.decoder
        , timeout = Just 30000
        , tracker = Nothing
        }


mutateWhatever :
    { method : String
    , url : String
    , body : Http.Body
    , toMsg : Result Http.Error () -> msg
    }
    -> Cmd msg
mutateWhatever cfg =
    Http.request
        { method = cfg.method
        , headers = csrfHeaders
        , url = cfg.url
        , body = cfg.body
        , expect = Http.expectWhatever cfg.toMsg
        , timeout = Just 30000
        , tracker = Nothing
        }


listOrWrapped : String -> Decoder a -> Decoder (List a)
listOrWrapped fieldName itemDecoder =
    D.oneOf
        [ D.list itemDecoder
        , D.field fieldName (D.list itemDecoder)
        ]


httpErrorToString : Http.Error -> String
httpErrorToString err =
    case err of
        Http.BadUrl url ->
            "Invalid URL: " ++ url

        Http.Timeout ->
            "Request timed out. Please try again."

        Http.NetworkError ->
            "Network error. Check your connection and try again."

        Http.BadStatus code ->
            "Server returned HTTP " ++ String.fromInt code ++ "."

        Http.BadBody msg ->
            "Unexpected server response: " ++ msg



-- BOOTSTRAP & AUTH


orgQuery : String -> String
orgQuery orgId =
    if String.isEmpty orgId then
        ""

    else
        "?orgId=" ++ Url.percentEncode orgId


getBootstrap : String -> (Result Http.Error Bootstrap -> msg) -> Cmd msg
getBootstrap orgId toMsg =
    getJson ("/api/bootstrap" ++ orgQuery orgId) Types.bootstrapDecoder toMsg


devLogin : (Result Http.Error () -> msg) -> Cmd msg
devLogin toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/auth/dev-login"
        , body = Http.emptyBody
        , toMsg = toMsg
        }


logout : (Result Http.Error () -> msg) -> Cmd msg
logout toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/auth/logout"
        , body = Http.emptyBody
        , toMsg = toMsg
        }


createOrg : { name : String, currency : String } -> (Result Http.Error Org -> msg) -> Cmd msg
createOrg payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/orgs"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "currency", E.string payload.currency )
                    ]
                )
        , decoder = D.field "org" Types.orgDecoder
        , toMsg = toMsg
        }


updateOrg : String -> { name : String, currency : String } -> (Result Http.Error () -> msg) -> Cmd msg
updateOrg orgId payload toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/orgs/" ++ Url.percentEncode orgId
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "currency", E.string payload.currency )
                    ]
                )
        , decoder = D.field "ok" D.bool |> D.map (\_ -> ())
        , toMsg = toMsg
        }


getOrgBilling : String -> (Result Http.Error OrgBilling -> msg) -> Cmd msg
getOrgBilling orgId toMsg =
    getJson ("/api/orgs/" ++ Url.percentEncode orgId ++ "/billing") Types.orgBillingDecoder toMsg


createBillingOrder :
    String
    -> { credits : Int, currency : String }
    -> (Result Http.Error String -> msg)
    -> Cmd msg
createBillingOrder orgId payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/orgs/" ++ Url.percentEncode orgId ++ "/billing/order"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "credits", E.int payload.credits )
                    , ( "currency", E.string payload.currency )
                    ]
                )
        , decoder = D.field "orderId" D.string
        , toMsg = toMsg
        }



-- INPUTS


getInputs : String -> (Result Http.Error (List InputSource) -> msg) -> Cmd msg
getInputs orgId toMsg =
    getJson ("/api/inputs" ++ orgQuery orgId) (listOrWrapped "inputs" Types.inputSourceDecoder) toMsg


createInput :
    { orgId : String
    , name : String
    , kind : String
    , accountId : Maybe String
    , config : E.Value
    , token : String
    , enabled : Bool
    }
    -> (Result Http.Error InputSource -> msg)
    -> Cmd msg
createInput payload toMsg =
    let
        fields =
            [ ( "orgId", E.string payload.orgId )
            , ( "name", E.string payload.name )
            , ( "kind", E.string payload.kind )
            , ( "config", payload.config )
            , ( "enabled", E.bool payload.enabled )
            ]
                ++ (case payload.accountId of
                        Just aid ->
                            if String.isEmpty (String.trim aid) then
                                []

                            else
                                [ ( "accountId", E.string (String.trim aid) ) ]

                        Nothing ->
                            []
                   )
                ++ (if String.isEmpty (String.trim payload.token) then
                        []

                    else
                        [ ( "secret", E.string (String.trim payload.token) ) ]
                   )
    in
    mutateJson
        { method = "POST"
        , url = "/api/inputs"
        , body = Http.jsonBody (E.object fields)
        , decoder = Types.inputSourceDecoder
        , toMsg = toMsg
        }


updateInput :
    String
    ->
        { name : String
        , kind : String
        , accountId : Maybe String
        , config : E.Value
        , secret : Maybe String
        , enabled : Bool
        }
    -> (Result Http.Error InputSource -> msg)
    -> Cmd msg
updateInput id payload toMsg =
    let
        fields =
            [ ( "name", E.string payload.name )
            , ( "kind", E.string payload.kind )
            , ( "config", payload.config )
            , ( "enabled", E.bool payload.enabled )
            ]
                ++ (case payload.accountId of
                        Just aid ->
                            if String.isEmpty (String.trim aid) then
                                []

                            else
                                [ ( "accountId", E.string (String.trim aid) ) ]

                        Nothing ->
                            []
                   )
                ++ (case payload.secret of
                        Just s ->
                            [ ( "secret", E.string s ) ]

                        Nothing ->
                            []
                   )
    in
    mutateJson
        { method = "PUT"
        , url = "/api/inputs/" ++ Url.percentEncode id
        , body = Http.jsonBody (E.object fields)
        , decoder = Types.inputSourceDecoder
        , toMsg = toMsg
        }


deleteInput : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteInput id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/inputs/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


testInput : String -> (Result Http.Error TestFetchResult -> msg) -> Cmd msg
testInput id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/inputs/" ++ id ++ "/test"
        , body = Http.emptyBody
        , decoder = Types.testFetchResultDecoder id
        , toMsg = toMsg
        }



-- OUTPUTS


getOutputs : String -> (Result Http.Error (List OutputChannel) -> msg) -> Cmd msg
getOutputs orgId toMsg =
    getJson ("/api/outputs" ++ orgQuery orgId) (listOrWrapped "outputs" Types.outputChannelDecoder) toMsg


createOutput :
    { orgId : String
    , name : String
    , description : String
    , fromEmail : String
    , optin : String
    }
    -> (Result Http.Error OutputChannel -> msg)
    -> Cmd msg
createOutput payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/outputs"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "orgId", E.string payload.orgId )
                    , ( "name", E.string payload.name )
                    , ( "description", E.string payload.description )
                    , ( "fromEmail", E.string payload.fromEmail )
                    , ( "doubleOptin", E.bool (payload.optin == "double") )
                    ]
                )
        , decoder = Types.outputChannelDecoder
        , toMsg = toMsg
        }


updateOutput :
    String
    ->
        { name : String
        , slug : String
        , description : String
        , fromName : String
        , fromEmail : String
        , replyTo : String
        , doubleOptin : Bool
        , publicSignup : Bool
        }
    -> (Result Http.Error OutputChannel -> msg)
    -> Cmd msg
updateOutput id payload toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/outputs/" ++ Url.percentEncode id
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "slug", E.string payload.slug )
                    , ( "description", E.string payload.description )
                    , ( "fromName", E.string payload.fromName )
                    , ( "fromEmail", E.string payload.fromEmail )
                    , ( "replyTo", E.string payload.replyTo )
                    , ( "doubleOptin", E.bool payload.doubleOptin )
                    , ( "publicSignup", E.bool payload.publicSignup )
                    ]
                )
        , decoder = Types.outputChannelDecoder
        , toMsg = toMsg
        }


deleteOutput : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteOutput id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/outputs/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }



-- ISSUES


getIssues : String -> (Result Http.Error (List Issue) -> msg) -> Cmd msg
getIssues orgId toMsg =
    getJson ("/api/issues" ++ orgQuery orgId) (listOrWrapped "issues" Types.issueDecoder) toMsg


encodeVariant : IssueVariant -> E.Value
encodeVariant v =
    E.object
        ([ ( "channel", E.string v.channel )
         , ( "subject", E.string v.subject )
         , ( "bodyMarkdown", E.string v.bodyMarkdown )
         , ( "bodyText", E.string v.bodyText )
         , ( "templateParams", E.list E.string v.templateParams )
         , ( "mediaUrls", E.list E.string v.mediaUrls )
         ]
            ++ (if String.isEmpty (String.trim v.templateName) then
                    []

                else
                    [ ( "templateName", E.string (String.trim v.templateName) ) ]
               )
            ++ (if String.isEmpty (String.trim v.templateLang) then
                    []

                else
                    [ ( "templateLang", E.string (String.trim v.templateLang) ) ]
               )
            ++ (if String.isEmpty (String.trim v.buttonUrlParam) then
                    []

                else
                    [ ( "buttonUrlParam", E.string (String.trim v.buttonUrlParam) ) ]
               )
        )


createIssue :
    { subject : String
    , bodyMarkdown : String
    , outputIds : List String
    , variants : List IssueVariant
    }
    -> (Result Http.Error Issue -> msg)
    -> Cmd msg
createIssue payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/issues"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "subject", E.string payload.subject )
                    , ( "bodyMarkdown", E.string payload.bodyMarkdown )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    , ( "variants", E.list encodeVariant payload.variants )
                    ]
                )
        , decoder = Types.issueDecoder
        , toMsg = toMsg
        }


updateIssue :
    String
    ->
        { subject : String
        , bodyMarkdown : String
        , outputIds : List String
        , variants : List IssueVariant
        }
    -> (Result Http.Error Issue -> msg)
    -> Cmd msg
updateIssue id payload toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/issues/" ++ id
        , body =
            Http.jsonBody
                (E.object
                    [ ( "subject", E.string payload.subject )
                    , ( "bodyMarkdown", E.string payload.bodyMarkdown )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    , ( "variants", E.list encodeVariant payload.variants )
                    ]
                )
        , decoder = Types.issueDecoder
        , toMsg = toMsg
        }


deleteIssue : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteIssue id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/issues/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


testSendIssue : String -> String -> (Result Http.Error () -> msg) -> Cmd msg
testSendIssue id email toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/api/issues/" ++ id ++ "/test-send"
        , body =
            if String.isEmpty (String.trim email) then
                Http.jsonBody (E.object [])

            else
                Http.jsonBody (E.object [ ( "to", E.string (String.trim email) ) ])
        , toMsg = toMsg
        }


publishIssue : String -> (Result Http.Error Issue -> msg) -> Cmd msg
publishIssue id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/issues/" ++ id ++ "/publish"
        , body = Http.emptyBody
        , decoder = D.field "issue" Types.issueDecoder
        , toMsg = toMsg
        }



-- DIGESTS


getDigests : String -> (Result Http.Error (List DigestRule) -> msg) -> Cmd msg
getDigests orgId toMsg =
    getJson ("/api/digests" ++ orgQuery orgId) (listOrWrapped "digests" Types.digestRuleDecoder) toMsg


createDigest :
    { name : String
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
    }
    -> (Result Http.Error DigestRule -> msg)
    -> Cmd msg
createDigest payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/digests"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "inputIds", E.list E.string payload.inputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    , ( "windowMode", E.string payload.filterMode )
                    , ( "upcomingDays", E.int payload.upcomingDays )
                    , ( "scheduleCron", E.string payload.cronSchedule )
                    , ( "useAi", E.bool payload.aiEnabled )
                    , ( "systemPrompt", E.string payload.aiPrompt )
                    , ( "approvalMode", E.string payload.approvalMode )
                    , ( "subjectTemplate", E.string payload.subjectTemplate )
                    , ( "enabled", E.bool payload.enabled )
                    ]
                )
        , decoder = Types.digestRuleDecoder
        , toMsg = toMsg
        }


updateDigest :
    String
    ->
        { name : String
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
        }
    -> (Result Http.Error DigestRule -> msg)
    -> Cmd msg
updateDigest id payload toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/digests/" ++ Url.percentEncode id
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "inputIds", E.list E.string payload.inputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    , ( "windowMode", E.string payload.filterMode )
                    , ( "upcomingDays", E.int payload.upcomingDays )
                    , ( "scheduleCron", E.string payload.cronSchedule )
                    , ( "useAi", E.bool payload.aiEnabled )
                    , ( "systemPrompt", E.string payload.aiPrompt )
                    , ( "approvalMode", E.string payload.approvalMode )
                    , ( "subjectTemplate", E.string payload.subjectTemplate )
                    , ( "enabled", E.bool payload.enabled )
                    ]
                )
        , decoder = Types.digestRuleDecoder
        , toMsg = toMsg
        }



-- MEDIA


uploadMedia : File -> (Result Http.Error UploadedMedia -> msg) -> Cmd msg
uploadMedia file toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/media"
        , body = Http.multipartBody [ Http.filePart "file" file ]
        , decoder = Types.uploadedMediaDecoder
        , toMsg = toMsg
        }


deleteDigest : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteDigest id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/digests/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


dryRunDigest : String -> (Result Http.Error DigestDryRunResult -> msg) -> Cmd msg
dryRunDigest id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/digests/" ++ id ++ "/dry-run"
        , body = Http.emptyBody
        , decoder = Types.digestDryRunDecoder id
        , toMsg = toMsg
        }



-- PEOPLE (SUBSCRIBERS & TEAM)


getSubscribers : String -> String -> (Result Http.Error (List Subscriber) -> msg) -> Cmd msg
getSubscribers orgId outputId toMsg =
    let
        params =
            (if String.isEmpty orgId then
                []

             else
                [ "orgId=" ++ Url.percentEncode orgId ]
            )
                ++ (if String.isEmpty outputId then
                        []

                    else
                        [ "outputId=" ++ Url.percentEncode outputId ]
                   )

        query =
            if List.isEmpty params then
                ""

            else
                "?" ++ String.join "&" params
    in
    getJson ("/api/people/subscribers" ++ query) (listOrWrapped "subscribers" Types.subscriberDecoder) toMsg


createSubscriber :
    { orgId : String
    , email : String
    , whatsapp : String
    , name : String
    , outputIds : List String
    }
    -> (Result Http.Error Subscriber -> msg)
    -> Cmd msg
createSubscriber payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/people/subscribers"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "orgId", E.string payload.orgId )
                    , ( "email", E.string payload.email )
                    , ( "whatsapp", E.string payload.whatsapp )
                    , ( "name", E.string payload.name )
                    , ( "output_ids", E.list E.string payload.outputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    ]
                )
        , decoder = Types.subscriberDecoder
        , toMsg = toMsg
        }



-- SENDER ACCOUNTS (EMAIL, WHATSAPP CLOUD API, WHATSAPP CHANNELS)


getAccounts : String -> (Result Http.Error (List SenderAccount) -> msg) -> Cmd msg
getAccounts orgId toMsg =
    getJson ("/api/accounts" ++ orgQuery orgId) (listOrWrapped "accounts" Types.senderAccountDecoder) toMsg


startInstagramOAuth : String -> (Result Http.Error Types.InstagramOAuthStart -> msg) -> Cmd msg
startInstagramOAuth orgId toMsg =
    getJson ("/api/instagram/oauth/start" ++ orgQuery orgId) Types.instagramOAuthStartDecoder toMsg


createAccount :
    { orgId : String
    , name : String
    , channel : String
    , provider : String
    , accountId : String
    , externalId : String
    , displayAddress : String
    , wabaId : String
    , templateName : String
    , apiBase : String
    , secret : String
    }
    -> (Result Http.Error SenderAccount -> msg)
    -> Cmd msg
createAccount payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/accounts"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "orgId", E.string payload.orgId )
                    , ( "name", E.string payload.name )
                    , ( "channel", E.string payload.channel )
                    , ( "provider", E.string payload.provider )
                    , ( "externalId", E.string payload.externalId )
                    , ( "displayAddress", E.string payload.displayAddress )
                    , ( "secret", E.string payload.secret )
                    , ( "config"
                      , E.object
                            [ ( "accountId", E.string payload.accountId )
                            , ( "wabaId", E.string payload.wabaId )
                            , ( "templateName", E.string payload.templateName )
                            , ( "templateLang", E.string "en" )
                            , ( "apiBase", E.string payload.apiBase )
                            , ( "igUserId", E.string payload.externalId )
                            ]
                      )
                    ]
                )
        , decoder = Types.senderAccountDecoder
        , toMsg = toMsg
        }


updateAccountName : SenderAccount -> String -> (Result Http.Error SenderAccount -> msg) -> Cmd msg
updateAccountName acct newName toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/accounts/" ++ Url.percentEncode acct.id
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string newName )
                    , ( "channel", E.string acct.channel )
                    , ( "displayAddress", E.string acct.displayAddress )
                    , ( "enabled", E.bool True )
                    ]
                )
        , decoder = Types.senderAccountDecoder
        , toMsg = toMsg
        }


deleteAccount : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteAccount id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/accounts/" ++ Url.percentEncode id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


setOutputAccounts : String -> List String -> (Result Http.Error (List SenderAccount) -> msg) -> Cmd msg
setOutputAccounts outputId accountIds toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/outputs/" ++ Url.percentEncode outputId ++ "/accounts"
        , body = Http.jsonBody (E.object [ ( "accountIds", E.list E.string accountIds ) ])
        , decoder = D.field "accounts" (D.list Types.senderAccountDecoder)
        , toMsg = toMsg
        }


updateOutputBranding : String -> ListBranding -> (Result Http.Error OutputChannel -> msg) -> Cmd msg
updateOutputBranding outputId branding toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/outputs/" ++ Url.percentEncode outputId ++ "/branding"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "brandName", E.string branding.brandName )
                    , ( "logoUrl", E.string branding.logoUrl )
                    , ( "accentColor", E.string branding.accentColor )
                    , ( "siteUrl", E.string branding.siteUrl )
                    , ( "footerText", E.string branding.footerText )
                    ]
                )
        , decoder = Types.outputChannelDecoder
        , toMsg = toMsg
        }


unsubscribe : String -> String -> (Result Http.Error () -> msg) -> Cmd msg
unsubscribe subscriberId outputId toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/people/subscribers/" ++ Url.percentEncode subscriberId ++ "/subscriptions/" ++ Url.percentEncode outputId
        , body = Http.emptyBody
        , toMsg = toMsg
        }


deleteSubscriber : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteSubscriber id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/people/subscribers/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


getUsers : (Result Http.Error (List TeamUser) -> msg) -> Cmd msg
getUsers toMsg =
    getJson "/api/people/users" (listOrWrapped "users" Types.teamUserDecoder) toMsg


updateUserPermissions : String -> Permissions -> (Result Http.Error Permissions -> msg) -> Cmd msg
updateUserPermissions userId perms toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/people/users/" ++ userId ++ "/permissions"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "orgAdminIds", E.list E.string perms.orgAdminIds )
                    , ( "orgBillingIds", E.list E.string perms.orgBillingIds )
                    , ( "inputReadIds", E.list E.string perms.inputReadIds )
                    , ( "outputDraftIds", E.list E.string perms.outputDraftIds )
                    , ( "outputPublishIds", E.list E.string perms.outputPublishIds )
                    , ( "subscriberManageIds", E.list E.string perms.subscriberManageIds )
                    ]
                )
        , decoder = D.field "permissions" Types.permissionsDecoder
        , toMsg = toMsg
        }
